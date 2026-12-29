//! The usage limit of the agent CLIs (P-56, P-60). Claude Code, Codex, Pi and OpenCode 2 save it in
//! the conversation. Antigravity CLI, Gemini CLI and Cursor CLI only print it. A text that Kartaro
//! does not know is not a limit: then the run fails as before.
//! Doc: docs/business-rules/workflow/runs.md

use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::Value;

use crate::schedule;
use crate::session::{Stores, open};
use crate::usage::lines;

/// The time after the reset of a limit before Kartaro starts the agent again.
const MARGIN_SECS: i64 = 60;

/// When the agent can start again, if it ended at a usage limit. A time in the past is not a limit.
/// `output` is the text of an agent that failed; empty for an agent that ended well.
pub(crate) fn limit_until(stores: &Stores, agent: &str, session: &str, output: &str) -> Option<i64> {
    let saved = || (!session.is_empty()).then(|| stores.file(agent, session)).flatten().map(|f| lines(&f));
    let reset = match agent {
        "claude" => last_limit(saved()?),
        "codex" => codex_limit(saved()?),
        "pi" => pi_limit(saved()?),
        "opencode" => opencode_limit(&last_idle(stores, session)?),
        "agy" | "gemini" => Some(crate::now() + quota_wait(output)?),
        "commandcode" => Some(crate::now() + commandcode_wait(output)?),
        "cursor-agent" => cursor_limit(output, &schedule::local_zone()),
        _ => None,
    };
    let until = reset? + MARGIN_SECS;
    (until > crate::now()).then_some(until)
}

/// The reset time in the last answer. An answer after the limit means that the agent worked again.
fn last_limit(lines: impl Iterator<Item = Value>) -> Option<i64> {
    let answer = |l: &Value| l["type"] == "assistant" && l["isSidechain"] != true;
    let last = lines.filter(answer).last()?;
    let limit = last["isApiErrorMessage"] == true && last["error"] == "rate_limit";
    limit.then(|| last["quotaLimits"]["resetsAt"].as_i64())?
}

/// Codex: the end of the last turn has the error, and the last `token_count` has the windows of the
/// account. A full window causes the limit. With two full windows, the later reset counts.
fn codex_limit(lines: impl Iterator<Item = Value>) -> Option<i64> {
    let (mut windows, mut limited) = (Value::Null, false);
    for line in lines {
        let event = &line["payload"];
        match event["type"].as_str() {
            Some("token_count") if event["rate_limits"].is_object() => windows = event["rate_limits"].clone(),
            Some("task_started" | "turn_started") => limited = false,
            Some("task_complete" | "turn_complete") => {
                limited = event["error"]["codex_error_info"] == "usage_limit_exceeded";
            }
            _ => {}
        }
    }
    let full = |w: &&Value| w["used_percent"].as_f64().is_some_and(|p| p >= 100.);
    let resets = [&windows["primary"], &windows["secondary"]].into_iter().filter(full);
    resets.filter_map(|w| w["resets_at"].as_i64()).max().filter(|_| limited)
}

/// Pi with a ChatGPT account: `You have hit your ChatGPT usage limit (plus plan). Try again in ~42 min.`
/// The other providers give no time.
fn pi_limit(lines: impl Iterator<Item = Value>) -> Option<i64> {
    let last = lines.filter(|l| l["message"]["role"] == "assistant").last()?;
    let message = &last["message"];
    let text = message["errorMessage"].as_str().filter(|t| t.contains("usage limit"))?;
    let minutes: i64 = text.split_once("Try again in ~")?.1.split_once(" min")?.0.parse().ok()?;
    Some(message["timestamp"].as_i64()? / 1000 + minutes * 60)
}

/// The end of the last turn of a conversation of OpenCode 2. OpenCode 1 has no such record.
fn last_idle(stores: &Stores, session: &str) -> Option<Value> {
    let sql = "SELECT data FROM session_message WHERE session_id = ?1 AND type = 'idle' ORDER BY seq DESC LIMIT 1";
    let text: String = open(&stores.opencode).ok()?.query_row(sql, [session], |r| r.get(0)).ok()?;
    serde_json::from_str(&text).ok()
}

/// OpenCode gives the time of the reset in the answer of the provider, or how long to wait.
fn opencode_limit(idle: &Value) -> Option<i64> {
    let error = &idle["error"];
    if error["status"] != 429 {
        return None;
    }
    let body = error["response"]["body"].as_str().and_then(|b| serde_json::from_str::<Value>(b).ok());
    let named = body.as_ref().and_then(|b| find_text(b, "resetsAt")).and_then(|t| t.parse::<jiff::Timestamp>().ok());
    named.map(|t| t.as_second()).or_else(|| {
        let wait = error["retryAfterMs"].as_i64()?;
        Some(idle["time"]["created"].as_i64()?.checked_add(wait)? / 1000)
    })
}

/// The first text with the name `key` in a JSON value.
fn find_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    match value {
        Value::Object(map) => {
            map.get(key).and_then(Value::as_str).or_else(|| map.values().find_map(|v| find_text(v, key)))
        }
        Value::Array(list) => list.iter().find_map(|v| find_text(v, key)),
        _ => None,
    }
}

/// The seconds to the reset in the last line about a quota. Antigravity CLI: `Individual quota
/// reached. … Resets in 3h32m38s.` Gemini CLI: `Your quota will reset after 16h03m18s.`
fn quota_wait(output: &str) -> Option<i64> {
    output
        .lines()
        .rev()
        .map(str::to_ascii_lowercase)
        .filter(|l| l.contains("quota"))
        .find_map(|line| ["resets in ", "will reset after "].iter().find_map(|mark| seconds(line.split_once(mark)?.1)))
}

/// Command Code: `You've reached your 5-hour usage limit. Resets in 3h 5m (9:40 PM).`
fn commandcode_wait(output: &str) -> Option<i64> {
    let line = output.lines().rev().find(|l| l.contains("You've reached "))?;
    seconds(&line.split_once("Resets in ")?.1.replace(' ', ""))
}

/// The seconds in a text that starts with a duration, for example `46h34m4s`.
fn seconds(text: &str) -> Option<i64> {
    let (mut total, mut rest) = (0., text);
    loop {
        let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
        let Ok(number) = rest[..end].parse::<f64>() else { break };
        let unit = &rest[end..];
        let (size, len) = match unit.as_bytes() {
            [b'm', b's', ..] => (0.001, 2),
            [b'd', ..] => (86_400., 1),
            [b'h', ..] => (3_600., 1),
            [b'm', ..] => (60., 1),
            [b's', ..] => (1., 1),
            _ => break,
        };
        total += number * size;
        rest = &unit[len..];
    }
    (total > 0.).then_some(total.ceil() as i64)
}

/// Cursor CLI gives only the last day of the month of the account: `Your usage limits will reset when
/// your monthly cycle ends on 8/14/2025.` The limit is over on the next day.
fn cursor_limit(output: &str, tz: &TimeZone) -> Option<i64> {
    let text = output.contains("usage limit").then(|| output.rsplit_once("cycle ends on "))??.1;
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '/').unwrap_or(text.len());
    let mut parts = text[..end].split('/').map(|n| n.parse::<i16>().ok());
    let (month, day, year) = (parts.next()??, parts.next()??, parts.next()??);
    let date = Date::new(year, month.try_into().ok()?, day.try_into().ok()?).ok()?;
    Some(schedule::hour_start(schedule::add_days(date, 1), 0, tz))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_last_answer_tells_the_limit() {
        // The fields of Claude Code 2.1.
        let limit = json!({"type": "assistant", "isSidechain": false, "isApiErrorMessage": true,
            "error": "rate_limit", "apiErrorStatus": 429,
            "quotaLimits": {"status": "rejected", "resetsAt": 1796676000, "rateLimitType": "five_hour"}});
        let answer = json!({"type": "assistant", "message": {"id": "a"}});
        let other = json!({"type": "assistant", "isApiErrorMessage": true, "error": "unknown"});
        let state = json!({"type": "cost-state"});
        let last = |list: &[&Value]| last_limit(list.iter().map(|v| (*v).clone()));
        assert_eq!(last(&[&answer, &limit, &state]), Some(1796676000));
        assert_eq!(last(&[&limit, &answer]), None);
        assert_eq!(last(&[&limit, &other]), None);
        assert_eq!(last(&[&state]), None);
    }

    #[test]
    fn a_reset_in_the_past_is_no_limit() {
        let dir = std::env::temp_dir().join(format!("kartaro-quota-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("projects/x")).unwrap();
        let stores = Stores::with(|name| (name == "CLAUDE_CONFIG_DIR").then(|| dir.clone()));
        let write = |at: i64| {
            let line = json!({"type": "assistant", "isApiErrorMessage": true, "error": "rate_limit",
                "quotaLimits": {"resetsAt": at}});
            std::fs::write(dir.join("projects/x/ID.jsonl"), format!("{line}\n")).unwrap();
        };
        let reset = crate::now() + 600;
        write(reset);
        assert_eq!(limit_until(&stores, "claude", "ID", ""), Some(reset + MARGIN_SECS));
        assert!(stores.last_write("claude", "ID").is_some_and(|at| at > 0));
        for (agent, id) in [("codex", "ID"), ("claude", ""), ("claude", "other")] {
            assert_eq!(limit_until(&stores, agent, id, ""), None);
        }
        write(1000);
        assert_eq!(limit_until(&stores, "claude", "ID", ""), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn codex_gives_the_reset_of_the_full_window() {
        // The fields of Codex 0.179 (`RateLimitSnapshot`, `TurnCompleteEvent`).
        let count = |first: f64, second: f64| {
            json!({"type": "event_msg", "payload": {"type": "token_count", "info": null, "rate_limits": {
                "primary": {"used_percent": first, "window_minutes": 300, "resets_at": 100},
                "secondary": {"used_percent": second, "window_minutes": 10080, "resets_at": 900}}}})
        };
        let end = |error: Value| json!({"type": "event_msg", "payload": {"type": "task_complete", "error": error}});
        let limit = end(json!({"message": "You’ve hit your usage limit.", "codex_error_info": "usage_limit_exceeded"}));
        let start = json!({"type": "event_msg", "payload": {"type": "task_started"}});
        let last = |list: &[&Value]| codex_limit(list.iter().map(|v| (*v).clone()));
        assert_eq!(last(&[&count(100., 40.), &limit]), Some(100));
        assert_eq!(last(&[&count(100., 100.), &limit]), Some(900));
        assert_eq!(last(&[&count(80., 40.), &limit]), None);
        assert_eq!(last(&[&count(100., 40.), &end(Value::Null)]), None);
        assert_eq!(last(&[&count(100., 40.), &limit, &start]), None);
    }

    #[test]
    fn pi_gives_the_minutes_to_the_reset() {
        let answer = |text: &str| {
            json!({"type": "message", "message": {"role": "assistant", "stopReason": "error",
                "errorMessage": text, "timestamp": 1_000_000}})
        };
        let limit = answer("You have hit your ChatGPT usage limit (plus plan). Try again in ~42 min.");
        let last = |list: &[&Value]| pi_limit(list.iter().map(|v| (*v).clone()));
        assert_eq!(last(&[&limit]), Some(1000 + 42 * 60));
        assert_eq!(last(&[&limit, &answer("This operation was aborted")]), None);
        assert_eq!(last(&[&answer("You have hit your ChatGPT usage limit.")]), None);
    }

    #[test]
    fn opencode_gives_the_reset_or_the_wait() {
        // A real record of OpenCode 2.6.6.
        let wait = json!({"time": {"created": 1797919555856i64}, "outcome": "failed", "error": {
            "type": "provider.free-limit", "message": "Free usage limit reached.", "status": 429,
            "response": {"body": r#"{"type":"error","error":{"type":"FreeUsageLimitError"}}"#},
            "retryAfterMs": 4342000}});
        assert_eq!(opencode_limit(&wait), Some(1797923897));
        let mut named = wait.clone();
        named["error"]["response"]["body"] = r#"{"error":{"metadata":[{"resetsAt":"2027-01-01T00:00:00Z"}]}}"#.into();
        assert_eq!(opencode_limit(&named), Some(1798761600));
        let auth = json!({"time": {"created": 1}, "error": {"status": 401, "retryAfterMs": 5}});
        assert_eq!(opencode_limit(&auth), None);
        assert_eq!(opencode_limit(&json!({"outcome": "succeeded"})), None);

        let dir = std::env::temp_dir().join(format!("kartaro-quota-db-{}", std::process::id()));
        let stores = Stores::with(|name| (name == "HOME").then(|| dir.clone()));
        assert_eq!(limit_until(&stores, "opencode", "s", ""), None);
        std::fs::create_dir_all(stores.opencode.parent().unwrap()).unwrap();
        let db = rusqlite::Connection::open(&stores.opencode).unwrap();
        db.execute_batch("CREATE TABLE session_message (session_id TEXT, type TEXT, seq INTEGER, data TEXT)").unwrap();
        let add = |seq: i64, data: &Value| {
            let sql = "INSERT INTO session_message VALUES ('s', 'idle', ?1, ?2)";
            db.execute(sql, (seq, data.to_string())).unwrap();
        };
        let mut limit = wait;
        limit["time"]["created"] = (crate::now() * 1000).into();
        add(1, &limit);
        assert!(limit_until(&stores, "opencode", "s", "").is_some_and(|at| at > crate::now() + 4342));
        add(2, &json!({"outcome": "succeeded"}));
        assert_eq!(limit_until(&stores, "opencode", "s", ""), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_output_gives_the_limit() {
        let agy = "text\nAGY_ERROR: {\"short_error\":\"RESOURCE_EXHAUSTED (code 429): Individual quota reached. \
                   Resets in 1h1m35s.\",\"status\":\"RESOURCE_EXHAUSTED\",\"error_code\":429}\n";
        assert_eq!(quota_wait(agy), Some(3695));
        let gemini = "You have exhausted your capacity on this model. Your quota will reset after 16h03m18s.";
        assert_eq!(quota_wait(gemini), Some(57_798));
        assert_eq!(quota_wait("The timer resets in 5s."), None);
        assert_eq!(quota_wait("quota reached. Resets in soon"), None);
        assert_eq!(
            [seconds("2d1h"), seconds("500ms."), seconds("7"), seconds("")],
            [Some(176_400), Some(1), None, None]
        );

        let cursor = "Error: You've hit your usage limit\nYour usage limits will reset when your monthly cycle ends on 8/14/2025.";
        assert_eq!(cursor_limit(cursor, &TimeZone::UTC), Some(1_755_216_000));
        assert_eq!(cursor_limit("usage limit: cycle ends on 14/40/2025", &TimeZone::UTC), None);
        assert_eq!(cursor_limit("the cycle ends on 8/14/2025", &TimeZone::UTC), None);

        let commandcode = "Error: You've reached your weekly usage limit. Resets in 2d 3h (Fri 9:40 PM).\nUpgrade.";
        assert_eq!(commandcode_wait(commandcode), Some(183_600));
        assert_eq!(commandcode_wait("You've reached today's limit on x. Resets in 1h 5m (9:40 PM)."), Some(3_900));
        assert_eq!(commandcode_wait("You've reached your 5-hour usage limit."), None);
        assert_eq!(commandcode_wait("Resets in 5m"), None);

        let stores = Stores::with(|_| None);
        let now = crate::now();
        assert!(limit_until(&stores, "agy", "", agy).is_some_and(|at| at >= now + 3695 + MARGIN_SECS));
        assert!(limit_until(&stores, "commandcode", "", commandcode).is_some());
        assert_eq!(limit_until(&stores, "gemini", "", ""), None);
        assert_eq!(limit_until(&stores, "cursor-agent", "", cursor), None, "in the past");
        assert_eq!(limit_until(&stores, "aider", "", agy), None);
    }
}
