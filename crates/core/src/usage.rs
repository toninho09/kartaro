//! The time, the tokens and the cost of the agents. The numbers come from the files of the
//! CLIs, which Kartaro only reads. A file that Kartaro cannot read gives no numbers.
//! Doc: docs/business-rules.md

use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::Serialize;
use serde_json::Value;

use crate::journal::OrLog;
use crate::schedule;
use crate::session::{Stores, open, opencode_table};

/// The use of one conversation, from its start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// The new input, without the cache.
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    /// US dollars. `None`: the CLI does not give it.
    pub cost: Option<f64>,
}

impl Usage {
    /// The use after `before`, which is an older use of the same conversation.
    pub(crate) fn since(&self, before: &Usage) -> Usage {
        Usage {
            input: (self.input - before.input).max(0),
            output: (self.output - before.output).max(0),
            cache_read: (self.cache_read - before.cache_read).max(0),
            cache_write: (self.cache_write - before.cache_write).max(0),
            cost: self.cost.map(|cost| (cost - before.cost.unwrap_or_default()).max(0.0)),
        }
    }

    fn add(&mut self, other: Usage) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        if let Some(cost) = other.cost {
            *self.cost.get_or_insert(0.) += cost;
        }
    }

    /// A cost of 0 with tokens is a model with no known price.
    fn known(mut self) -> Option<Usage> {
        self.cost = self.cost.filter(|c| *c > 0.);
        (self.input + self.output + self.cache_read + self.cache_write > 0).then_some(self)
    }
}

/// The sum of some conversations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Spent {
    /// The work time. `None`: not known.
    pub secs: Option<i64>,
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cost: Option<f64>,
    /// The number of conversations, and how many of them have tokens and a cost.
    pub sessions: i64,
    pub with_tokens: i64,
    pub with_cost: i64,
}

impl Spent {
    pub fn add(&mut self, other: &Spent) {
        if let Some(secs) = other.secs {
            *self.secs.get_or_insert(0) += secs;
        }
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        if let Some(cost) = other.cost {
            *self.cost.get_or_insert(0.) += cost;
        }
        self.sessions += other.sessions;
        self.with_tokens += other.with_tokens;
        self.with_cost += other.with_cost;
    }

    pub fn time_text(&self) -> Option<String> {
        self.secs.map(|s| match s {
            0..60 => format!("{s}s"),
            60..3600 => format!("{}m", s / 60),
            _ => format!("{}h {}m", s / 3600, s % 3600 / 60),
        })
    }

    /// The tokens, for example `12k in · 3.4k out · 1.2M cache`.
    pub fn tokens_text(&self) -> String {
        if self.with_tokens == 0 {
            return "tokens not reported".into();
        }
        let cache = self.cache_read + self.cache_write;
        let plus = if self.with_tokens < self.sessions { "+" } else { "" };
        format!("{}{plus} in · {}{plus} out · {}{plus} cache", count(self.input), count(self.output), count(cache))
    }

    /// `+`: some conversations have no cost.
    pub fn cost_text(&self) -> Option<String> {
        self.cost.map(|c| format!("${c:.2}{}", if self.with_cost < self.sessions { "+" } else { "" }))
    }

    /// The part of the budget in use when it is used up, for example `$5.10/$5.00`. 0 = no limit.
    pub(crate) fn over(&self, cents: i64, tokens: i64) -> Option<String> {
        let cost = self.cost.unwrap_or(0.);
        let used = self.input + self.output;
        if cents > 0 && (cost * 100.).round() as i64 >= cents {
            return Some(format!("${cost:.2}/${:.2}", cents as f64 / 100.));
        }
        (tokens > 0 && used >= tokens).then(|| format!("{}/{} tokens", count(used), count(tokens)))
    }

    /// All the facts in one line. `None`: there is no conversation.
    pub fn text(&self) -> Option<String> {
        let facts = [self.time_text(), Some(self.tokens_text()), self.cost_text()];
        (self.sessions > 0).then(|| facts.into_iter().flatten().collect::<Vec<_>>().join(" · "))
    }
}

/// The use of one agent CLI in the runs and the plans.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AgentUsage {
    pub agent: String,
    /// The number of cards with a run of the agent.
    pub cards: i64,
    /// How many times a card of the agent went from review back to todo.
    pub returned: i64,
    pub spent: Spent,
}

/// How good the work of one agent with one model is, and its cost. Only the cards that
/// the human or an agent moved from `review` to `done` count.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct AgentQuality {
    pub agent: String,
    /// Empty: the CLI selected the model.
    pub model: String,
    /// The cards that the agent worked on, as the author or as a reviewer.
    pub cards: i64,
    /// The cards that the agent reviewed.
    pub reviewed: i64,
    /// The approved cards of which the agent is the last author.
    pub approved: i64,
    /// The approved cards that never went back from the review.
    pub first_try: i64,
    /// How many times these cards went from `review` back to `todo`.
    pub returned: i64,
    /// How many times the check command failed for these cards.
    pub failed_checks: i64,
    /// The runs of this agent and model in `cards`, with its reviews.
    pub spent: Spent,
    /// The time and the cost of the conversations that have the two values.
    pub timed_secs: i64,
    pub timed_cost: f64,
}

impl AgentQuality {
    /// For example `claude opus`.
    pub fn label(&self) -> String {
        format!("{} {}", self.agent, self.model).trim_end().into()
    }

    /// For example `9 cards · 7 of 9 approved the first time · 3 back from review · 1 failed check`.
    pub fn text(&self) -> String {
        let mut text = format!("{} card{}", self.cards, if self.cards == 1 { "" } else { "s" });
        if self.approved > 0 {
            text += &format!(" · {} of {} approved the first time", self.first_try, self.approved);
        }
        if self.returned > 0 {
            text += &format!(" · {} back from review", self.returned);
        }
        if self.failed_checks > 0 {
            text +=
                &format!(" · {} failed check{}", self.failed_checks, if self.failed_checks == 1 { "" } else { "s" });
        }
        if self.reviewed > 0 {
            text += &format!(" · {} reviewed", self.reviewed);
        }
        text
    }

    /// The mean cost of a card, for example `$1.20 per card`. `+`: some conversations have no cost.
    pub fn card_cost(&self) -> Option<String> {
        let cost = self.spent.cost.filter(|_| self.cards > 0)? / self.cards as f64;
        let plus = if self.spent.with_cost < self.spent.sessions { "+" } else { "" };
        Some(format!("${cost:.2}{plus} per card"))
    }

    /// The cost of one hour of work, for example `$4.80/hour`. `None`: no conversation has a time and a cost.
    pub fn hour_cost(&self) -> Option<String> {
        (self.timed_secs > 0).then(|| format!("${:.2}/hour", self.timed_cost * 3600. / self.timed_secs as f64))
    }
}

/// What started a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostKind {
    Workflow,
    Plan,
    /// "Run agent".
    Task,
    Schedule,
    /// A conversation of a project with no card.
    Chat,
}

impl CostKind {
    pub const ALL: [CostKind; 5] =
        [CostKind::Workflow, CostKind::Plan, CostKind::Task, CostKind::Schedule, CostKind::Chat];

    /// The value of `agent_sessions.kind`.
    pub(crate) fn key(self) -> &'static str {
        match self {
            CostKind::Workflow => "run",
            CostKind::Plan => "plan",
            CostKind::Task => "task",
            CostKind::Schedule => "schedule",
            CostKind::Chat => "chat",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CostKind::Workflow => "Workflow",
            CostKind::Plan => "Plans",
            CostKind::Task => "Run agent",
            CostKind::Schedule => "Schedules",
            CostKind::Chat => "Conversations",
        }
    }
}

/// The use of a plan: its planner and the agents of its cards.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanCost {
    pub id: i64,
    pub goal: String,
    pub spent: Spent,
}

/// The use of a card: its runs and "Run agent".
#[derive(Clone, Debug, PartialEq)]
pub struct CardCost {
    pub reference: String,
    pub title: String,
    pub spent: Spent,
}

/// The use of all the agents of a project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectCosts {
    pub total: Spent,
    /// Only the kinds with a conversation, in the order of `CostKind::ALL`.
    pub kinds: Vec<(CostKind, Spent)>,
    /// Only the days with a conversation, oldest first. A conversation counts on the day of its start.
    pub days: Vec<(Date, Spent)>,
    pub agents: Vec<AgentUsage>,
    /// The highest cost first.
    pub plans: Vec<PlanCost>,
    /// The cards with the highest cost first, at most `TOP_CARDS`. A deleted card is not in the list.
    pub cards: Vec<CardCost>,
}

/// The number of cards in `ProjectCosts::cards`.
pub const TOP_CARDS: usize = 10;

/// The minimum number of cards with data that gives an estimate.
pub const MIN_ESTIMATE_CARDS: usize = 5;

/// The estimate of the cost and the tokens of a draft plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct DraftEstimate {
    /// US dollars. `None`: fewer than 5 cards have cost data.
    pub cost: Option<EstimateRange>,
    /// New input and output tokens, without cache. `None`: fewer than 5 cards have token data.
    pub tokens: Option<EstimateRange>,
}

/// The first quartile, the median and the third quartile, times the number of cards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct EstimateRange {
    pub low: f64,
    pub median: f64,
    pub high: f64,
}

/// The estimate range of `values`, times `cards`. `None`: fewer than `MIN_ESTIMATE_CARDS` values.
/// The quartiles interpolate between the closest ranks.
pub(crate) fn estimate_range(values: &mut [f64], cards: usize) -> Option<EstimateRange> {
    if values.len() < MIN_ESTIMATE_CARDS {
        return None;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| {
        let pos = q * (values.len() - 1) as f64;
        let i = pos.floor() as usize;
        let j = pos.ceil() as usize;
        values[i] + (values[j] - values[i]) * (pos - i as f64)
    };
    let cards = cards as f64;
    Some(EstimateRange { low: at(0.25) * cards, median: at(0.5) * cards, high: at(0.75) * cards })
}

/// The start of the last `days` days, with today.
pub fn since_days(days: i64, now: i64, tz: &TimeZone) -> i64 {
    schedule::hour_start(schedule::add_days(schedule::local_date(now, tz), 1 - days), 0, tz)
}

/// The order of the costs: the highest cost first, then the most output.
pub(crate) fn by_cost(a: &Spent, b: &Spent) -> Ordering {
    b.cost.unwrap_or(0.).total_cmp(&a.cost.unwrap_or(0.)).then(b.output.cmp(&a.output))
}

/// A short number: `950`, `3.4k`, `120k`, `1.2M`.
pub fn count(n: i64) -> String {
    let short = |v: f64, unit: &str| if v < 10. { format!("{v:.1}{unit}") } else { format!("{v:.0}{unit}") };
    match n {
        ..1_000 => n.to_string(),
        1_000..999_500 => short(n as f64 / 1e3, "k"),
        _ => short(n as f64 / 1e6, "M"),
    }
}

/// The use of the conversation `id` of `agent`. `None`: the CLI does not give it.
pub(crate) fn read(stores: &Stores, agent: &str, id: &str) -> Option<Usage> {
    if id.is_empty() {
        return None;
    }
    match agent {
        "claude" => read_claude(&stores.file(agent, id)?),
        "pi" => read_pi(&stores.file(agent, id)?),
        "codex" => read_codex(&stores.file(agent, id)?),
        "commandcode" => read_commandcode(&stores.file(agent, id)?),
        "copilot" => read_copilot(&stores.file(agent, id)?),
        "junie" => read_junie(&stores.file(agent, id)?),
        "opencode" => read_opencode(&stores.opencode, id).or_log("usage.read")?,
        "gemini" => read_gemini(stores, id),
        "agy" => read_agy(&stores.agy, id).or_log("usage.read")?,
        _ => None,
    }
}

/// The JSON lines of a file. A line that is not JSON is left out.
pub(crate) fn lines(file: &Path) -> impl Iterator<Item = Value> + use<> {
    let file = std::fs::File::open(file).ok().map(BufReader::new);
    file.into_iter().flat_map(|f| f.split(b'\n').map_while(Result::ok)).filter_map(|l| serde_json::from_slice(&l).ok())
}

fn number(value: &Value, key: &str) -> i64 {
    value[key].as_i64().unwrap_or(0)
}

/// `cost-state` has the total of the conversation with its subagents. Claude Code writes it at the
/// end of the process. A process that was killed has messages after it: then the sum of the
/// messages is the use, with no cost.
fn read_claude(file: &Path) -> Option<Usage> {
    let mut total = None;
    // One message can have many lines. The last one has the final numbers.
    let mut messages: HashMap<String, Usage> = HashMap::new();
    let mut add = |line: &Value| {
        let (message, usage) = (&line["message"], &line["message"]["usage"]);
        let Some(id) = message["id"].as_str().filter(|_| line["type"] == "assistant" && usage.is_object()) else {
            return false;
        };
        let usage = Usage {
            input: number(usage, "input_tokens"),
            output: number(usage, "output_tokens"),
            cache_read: number(usage, "cache_read_input_tokens"),
            cache_write: number(usage, "cache_creation_input_tokens"),
            cost: None,
        };
        // An error message of the CLI itself uses nothing.
        let real = usage != Usage::default();
        if real {
            messages.insert(id.to_string(), usage);
        }
        real
    };
    for line in lines(file) {
        if line["type"] == "cost-state" {
            let mut sum = Usage { cost: line["totalCostUSD"].as_f64(), ..Default::default() };
            for model in line["modelUsage"].as_object().into_iter().flat_map(|m| m.values()) {
                sum.add(Usage {
                    input: number(model, "inputTokens"),
                    output: number(model, "outputTokens"),
                    cache_read: number(model, "cacheReadInputTokens"),
                    cache_write: number(model, "cacheCreationInputTokens"),
                    cost: None,
                });
            }
            total = Some(sum);
        } else if add(&line) {
            total = None;
        }
    }
    if total.is_none() {
        let agents = std::fs::read_dir(file.with_extension("").join("subagents"));
        for agent in agents.into_iter().flatten().flatten() {
            lines(&agent.path()).for_each(|line| {
                add(&line);
            });
        }
    }
    total.unwrap_or_else(|| sum(messages.into_values())).known()
}

fn sum(list: impl Iterator<Item = Usage>) -> Usage {
    list.fold(Usage::default(), |mut all, one| {
        all.add(one);
        all
    })
}

fn read_pi(file: &Path) -> Option<Usage> {
    let one = |line: Value| {
        let usage = &line["message"]["usage"];
        Usage {
            input: number(usage, "input"),
            output: number(usage, "output"),
            cache_read: number(usage, "cacheRead"),
            cache_write: number(usage, "cacheWrite"),
            cost: usage["cost"]["total"].as_f64(),
        }
    };
    sum(lines(file).map(one)).known()
}

/// The input of Command Code includes the tokens of the cache.
fn read_commandcode(file: &Path) -> Option<Usage> {
    let one = |line: Value| {
        let usage = &line["usage"];
        let (cache_read, cache_write) = (number(usage, "cacheReadTokens"), number(usage, "cacheWriteTokens"));
        Usage {
            input: (number(usage, "inputTokens") - cache_read - cache_write).max(0),
            output: number(usage, "outputTokens"),
            cache_read,
            cache_write,
            cost: usage["costUsd"].as_f64(),
        }
    };
    sum(lines(file).map(one)).known()
}

/// Each answer of a model, also in a subagent, has its own numbers.
fn read_junie(file: &Path) -> Option<Usage> {
    let answers = lines(file).map(|mut l| l["event"]["agentEvent"].take());
    let answers = answers.filter(|e| e["kind"] == "LlmResponseMetadataEvent");
    let one = |model: &Value| Usage {
        input: number(model, "inputTokens"),
        output: number(model, "outputTokens"),
        cache_read: number(model, "cacheInputTokens"),
        cache_write: number(model, "cacheCreateTokens"),
        cost: model["cost"].as_f64(),
    };
    let models = answers.flat_map(|e| e["modelUsage"].as_array().into_iter().flatten().map(one).collect::<Vec<_>>());
    sum(models).known()
}

/// The price of one AI credit of GitHub, in US dollars.
const COPILOT_CREDIT: f64 = 0.01;

/// Copilot CLI writes the use at the end of the process, so a process that was killed has none. The
/// input includes the tokens of the cache.
fn read_copilot(file: &Path) -> Option<Usage> {
    let end = lines(file).filter(|l| l["type"] == "session.shutdown").last()?;
    let one = |model: &Value| {
        let usage = &model["usage"];
        let (cache_read, cache_write) = (number(usage, "cacheReadTokens"), number(usage, "cacheWriteTokens"));
        Usage {
            input: (number(usage, "inputTokens") - cache_read - cache_write).max(0),
            output: number(usage, "outputTokens"),
            cache_read,
            cache_write,
            cost: model["totalNanoAiu"].as_f64().map(|nano| nano / 1e9 * COPILOT_CREDIT),
        }
    };
    sum(end["data"]["modelMetrics"].as_object()?.values().map(one)).known()
}

/// The last `token_count` has the total. Not tested with a real Codex.
fn read_codex(file: &Path) -> Option<Usage> {
    let totals = lines(file).filter(|l| l["payload"]["type"] == "token_count");
    let total = totals.map(|l| l["payload"]["info"]["total_token_usage"].clone()).filter(Value::is_object).last()?;
    let cached = number(&total, "cached_input_tokens");
    Usage {
        input: (number(&total, "input_tokens") - cached).max(0),
        output: number(&total, "output_tokens"),
        cache_read: cached,
        ..Default::default()
    }
    .known()
}

/// A subagent is a child conversation.
fn read_opencode(db: &Path, id: &str) -> rusqlite::Result<Option<Usage>> {
    let conn = open(db)?;
    let table = opencode_table(&conn, id);
    let sql = format!(
        "WITH RECURSIVE tree(id) AS (SELECT ?1 UNION SELECT s.id FROM {table} s JOIN tree ON s.parent_id = tree.id) \
         SELECT COALESCE(SUM(tokens_input), 0), COALESCE(SUM(tokens_output + tokens_reasoning), 0), \
                COALESCE(SUM(tokens_cache_read), 0), COALESCE(SUM(tokens_cache_write), 0), SUM(cost) \
         FROM {table} WHERE id IN tree"
    );
    let usage = conn.query_row(&sql, [id], |r| {
        Ok(Usage {
            input: r.get(0)?,
            output: r.get(1)?,
            cache_read: r.get(2)?,
            cache_write: r.get(3)?,
            cost: r.get(4)?,
        })
    })?;
    Ok(usage.known())
}

/// The input of Gemini CLI includes the cache. A message can have many lines; the last one is final.
/// The fields come from its source code. Not tested with a real Gemini CLI.
fn read_gemini(stores: &Stores, id: &str) -> Option<Usage> {
    let mut messages = HashMap::new();
    for file in stores.with_subagents("gemini", id) {
        for line in lines(&file) {
            let tokens = &line["tokens"];
            if let (Some(message), true) = (line["id"].as_str(), tokens.is_object()) {
                let cached = number(tokens, "cached");
                let usage = Usage {
                    input: (number(tokens, "input") - cached).max(0) + number(tokens, "tool"),
                    output: number(tokens, "output") + number(tokens, "thoughts"),
                    cache_read: cached,
                    ..Default::default()
                };
                messages.insert(message.to_string(), usage);
            }
        }
    }
    sum(messages.into_values()).known()
}

/// Antigravity CLI keeps one protobuf message for each answer. Its field 1.4 has the tokens: 2 = new
/// input, 3 = output with the thoughts, 4 = cache write, 5 = cache read. A subagent has its own conversation.
fn read_agy(root: &Path, id: &str) -> rusqlite::Result<Option<Usage>> {
    let tree = "WITH RECURSIVE tree(id) AS (SELECT ?1 UNION SELECT s.conversation_id FROM conversation_summaries s \
                JOIN tree ON s.parent_conversation_id = tree.id) SELECT id FROM tree";
    let ids: Vec<String> = open(&root.join("conversation_summaries.db"))?
        .prepare(tree)?
        .query_map([id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut total = Usage::default();
    for id in ids {
        let Ok(conn) = open(&root.join("conversations").join(format!("{id}.db"))) else { continue };
        let mut stmt = conn.prepare("SELECT data FROM gen_metadata")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let data: Vec<u8> = row.get(0)?;
            let tokens = message(&data, 1).and_then(|m| message(m, 4)).unwrap_or_default();
            let count = |field| proto(tokens).find(|f| f.0 == field).map_or(0, |f| f.1 as i64);
            total.add(Usage {
                input: count(2),
                output: count(3),
                cache_write: count(4),
                cache_read: count(5),
                cost: None,
            });
        }
    }
    Ok(total.known())
}

/// The message in the field `number` of a protobuf message.
fn message(data: &[u8], number: u64) -> Option<&[u8]> {
    proto(data).find(|f| f.0 == number).map(|f| f.2)
}

/// The fields of a protobuf message: the number, the value of an integer and the bytes of the other
/// types. It stops at data that is not correct.
fn proto(mut data: &[u8]) -> impl Iterator<Item = (u64, u64, &[u8])> {
    fn varint(data: &mut &[u8]) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (byte, rest) = data.split_first()?;
            *data = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if *byte < 0x80 {
                return Some(value);
            }
        }
        None
    }
    std::iter::from_fn(move || {
        let key = varint(&mut data)?;
        let len = match key & 7 {
            0 => return Some((key >> 3, varint(&mut data)?, &[][..])),
            1 => 8,
            2 => usize::try_from(varint(&mut data)?).ok()?,
            5 => 4,
            _ => return None,
        };
        let (bytes, rest) = data.split_at_checked(len)?;
        data = rest;
        Some((key >> 3, 0, bytes))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(input: i64, output: i64, cache_read: i64, cache_write: i64, cost: Option<f64>) -> Option<Usage> {
        Some(Usage { input, output, cache_read, cache_write, cost })
    }

    #[test]
    fn each_cli_gives_its_use() {
        let dir = std::env::temp_dir().join(format!("kartaro-usage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let stores = Stores {
            claude: dir.join("claude"),
            codex: dir.join("codex"),
            pi: dir.join("pi"),
            opencode: dir.join("opencode.db"),
            agy: dir.join("agy"),
            cursor: dir.join("cursor"),
            gemini: dir.join("gemini"),
            commandcode: dir.join("commandcode"),
            copilot: dir.join("copilot"),
            junie: dir.join("junie"),
            grok: dir.join("grok"),
        };
        for agent in ["claude", "pi", "codex", "opencode", "agy", "gemini", "commandcode", "copilot", "junie"] {
            assert_eq!(read(&stores, agent, "x"), None);
            assert_eq!(read(&stores, agent, ""), None);
        }
        let write = |path: &str, text: &str| {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };

        let message = |id: &str, out: i64| {
            format!(
                r#"{{"type":"assistant","message":{{"id":"{id}","usage":{{"input_tokens":2,"output_tokens":{out},"cache_read_input_tokens":10,"cache_creation_input_tokens":5}}}}}}"#
            )
        };
        let state = r#"{"type":"cost-state","totalCostUSD":0.5,"modelUsage":{"a":{"inputTokens":3,"outputTokens":40,"cacheReadInputTokens":7,"cacheCreationInputTokens":1},"b":{"inputTokens":1,"outputTokens":2}}}"#;
        write("claude/-r/c.jsonl", &format!("{}\nnot json\n{state}\n", message("m1", 9)));
        assert_eq!(read(&stores, "claude", "c"), usage(4, 42, 7, 1, Some(0.5)));
        // The process was killed after the last total. A message counts one time.
        let killed = [message("m1", 9), state.into(), message("m2", 1), message("m2", 6)].join("\n");
        write("claude/-r/k.jsonl", &killed);
        write("claude/-r/k/subagents/agent-1.jsonl", &message("m3", 100));
        assert_eq!(read(&stores, "claude", "k"), usage(6, 115, 30, 15, None));

        let pi = r#"{"message":{"usage":{"input":8,"output":3,"cacheRead":2,"cacheWrite":1,"cost":{"total":0.25}}}}"#;
        write("pi/--r--/1_p.jsonl", &format!("{{\"type\":\"session\"}}\n{pi}\n{pi}\n"));
        assert_eq!(read(&stores, "pi", "p"), usage(16, 6, 4, 2, Some(0.5)));

        let codex = |n: i64| {
            format!(
                r#"{{"payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":{n},"cached_input_tokens":4,"output_tokens":5}}}}}}}}"#
            )
        };
        let empty = r#"{"payload":{"type":"token_count","info":null}}"#;
        write("codex/2026/01/02/rollout-1-d.jsonl", &[codex(6), codex(10), empty.into()].join("\n"));
        assert_eq!(read(&stores, "codex", "d"), usage(6, 5, 4, 0, None));

        let turn = r#"{"type":"message","usage":{"inputTokens":100,"outputTokens":5,"cacheReadTokens":60,"cacheWriteTokens":10,"costUsd":0.25}}"#;
        write("commandcode/repo/e.jsonl", &[r#"{"type":"session","id":"e"}"#, turn, turn].join("\n"));
        assert_eq!(read(&stores, "commandcode", "e"), usage(60, 10, 120, 20, Some(0.5)));

        let answer = r#"{"kind":"SessionA2uxEvent","event":{"agentEvent":{"kind":"LlmResponseMetadataEvent","modelUsage":[{"cost":0.25,"inputTokens":10,"cacheInputTokens":4,"cacheCreateTokens":2,"outputTokens":3}]}}}"#;
        write("junie/j/events.jsonl", &[r#"{"kind":"TaskState"}"#, answer, answer].join("\n"));
        assert_eq!(read(&stores, "junie", "j"), usage(20, 6, 8, 4, Some(0.5)));

        let start = r#"{"type":"session.start","data":{}}"#;
        let end = r#"{"type":"session.shutdown","data":{"modelMetrics":{"a":{"usage":{"inputTokens":100,"outputTokens":5,"cacheReadTokens":60,"cacheWriteTokens":10},"totalNanoAiu":50000000000}}}}"#;
        write("copilot/p/events.jsonl", &[start, end].join("\n"));
        assert_eq!(read(&stores, "copilot", "p"), usage(30, 5, 60, 10, Some(0.5)));
        write("copilot/killed/events.jsonl", start);
        assert_eq!(read(&stores, "copilot", "killed"), None);

        let db = rusqlite::Connection::open(&stores.opencode).unwrap();
        db.execute_batch(
            "CREATE TABLE session (id TEXT, parent_id TEXT, cost REAL, tokens_input INTEGER, tokens_output INTEGER, \
             tokens_reasoning INTEGER, tokens_cache_read INTEGER, tokens_cache_write INTEGER);
             INSERT INTO session VALUES ('o', NULL, 0, 1, 2, 3, 4, 5), ('child', 'o', 0, 10, 0, 0, 0, 0), \
             ('other', NULL, 1.5, 7, 0, 0, 0, 0);",
        )
        .unwrap();
        assert_eq!(read(&stores, "opencode", "o"), usage(11, 5, 4, 5, None));
        assert_eq!(read(&stores, "opencode", "other"), usage(7, 0, 0, 0, Some(1.5)));
        assert_eq!(read(&stores, "opencode", "none"), None);
        // OpenCode 2 copies the old conversations to a new table.
        db.execute_batch(
            "CREATE TABLE session_v2 AS SELECT * FROM session WHERE id = 'other';
             UPDATE session_v2 SET tokens_input = 9; INSERT INTO session_v2 VALUES ('kid', 'other', 1, 1, 0, 0, 0, 0);",
        )
        .unwrap();
        assert_eq!(read(&stores, "opencode", "other"), usage(10, 0, 0, 0, Some(2.5)));
        assert_eq!(read(&stores, "opencode", "o"), usage(11, 5, 4, 5, None));

        let gemini = |id: &str, out: i64| {
            format!(
                r#"{{"id":"{id}","type":"gemini","tokens":{{"input":10,"output":{out},"cached":4,"thoughts":3,"tool":1,"total":0}}}}"#
            )
        };
        let id = "12345678-aaaa";
        let first = format!(r#"{{"sessionId":"{id}","kind":"main"}}"#);
        write(
            "gemini/repo/chats/session-2026-12-22T10-00-12345678.jsonl",
            &[first, gemini("a", 1), gemini("a", 2)].join("\n"),
        );
        write(&format!("gemini/repo/chats/{id}/sub.jsonl"), &gemini("b", 5));
        assert_eq!(read(&stores, "gemini", id), usage(14, 13, 8, 0, None));
        assert_eq!(read(&stores, "gemini", "12345678-bbbb"), None);

        // The field 1 has the text `x` (3), a number of 8 bytes (9) and the tokens (4): 300 in, 40 out, 7 cache.
        let tokens = [0x10, 0xac, 0x02, 0x18, 40, 0x28, 7];
        let mut inner = vec![0x1a, 1, b'x', 0x49, 0, 0, 0, 0, 0, 0, 0, 0, 0x22, tokens.len() as u8];
        inner.extend(tokens);
        let data = [vec![0x0a, inner.len() as u8], inner].concat();
        std::fs::create_dir_all(dir.join("agy/conversations")).unwrap();
        for id in ["g", "sub"] {
            let db = rusqlite::Connection::open(dir.join(format!("agy/conversations/{id}.db"))).unwrap();
            db.execute_batch("CREATE TABLE gen_metadata (idx INTEGER, data BLOB)").unwrap();
            db.execute("INSERT INTO gen_metadata VALUES (0, ?1), (1, x'0aff'), (2, x'0f')", [&data]).unwrap();
        }
        rusqlite::Connection::open(dir.join("agy/conversation_summaries.db"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE conversation_summaries (conversation_id TEXT, parent_conversation_id TEXT);
                 INSERT INTO conversation_summaries VALUES ('g', ''), ('sub', 'g'), ('gone', 'g');",
            )
            .unwrap();
        assert_eq!(read(&stores, "agy", "g"), usage(600, 80, 14, 0, None));
        assert_eq!(read(&stores, "agy", "none"), None);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_days_start_at_midnight() {
        let day = 86_400;
        assert_eq!(since_days(1, 5 * day + 7, &TimeZone::UTC), 5 * day);
        assert_eq!(since_days(3, 5 * day, &TimeZone::UTC), 3 * day);
        assert_eq!(
            CostKind::ALL.map(CostKind::label),
            ["Workflow", "Plans", "Run agent", "Schedules", "Conversations"]
        );
    }

    #[test]
    fn the_texts_show_what_is_missing() {
        assert_eq!(Spent::default().text(), None);
        let one = Spent { sessions: 1, ..Default::default() };
        assert_eq!(one.text().unwrap(), "tokens not reported");
        let mut all = Spent {
            secs: Some(3_725),
            input: 950,
            output: 3_400,
            cache_read: 1_200_000,
            cache_write: 0,
            cost: Some(0.421),
            sessions: 1,
            with_tokens: 1,
            with_cost: 1,
        };
        assert_eq!(all.text().unwrap(), "1h 2m · 950 in · 3.4k out · 1.2M cache · $0.42");
        all.add(&one);
        assert_eq!(all.text().unwrap(), "1h 2m · 950+ in · 3.4k+ out · 1.2M+ cache · $0.42+");
        assert_eq!([count(999), count(12_300), count(999_600)], ["999", "12k", "1.0M"]);
    }
}
