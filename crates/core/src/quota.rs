//! The usage limit of an agent CLI (P-56). Only Claude Code: the other CLIs have no format that is known.

use serde_json::Value;

use crate::session::Stores;
use crate::usage::lines;

/// The time after the reset of a limit before Kartaro starts the agent again.
const MARGIN_SECS: i64 = 60;

/// When the agent can start again, if its conversation ended at a usage limit. A time in the past
/// is not a limit.
pub(crate) fn limit_until(stores: &Stores, agent: &str, session: &str) -> Option<i64> {
    if agent != "claude" || session.is_empty() {
        return None;
    }
    let until = last_limit(lines(&stores.file(agent, session)?))? + MARGIN_SECS;
    (until > crate::now()).then_some(until)
}

/// The reset time in the last answer. An answer after the limit means that the agent worked again.
fn last_limit(lines: impl Iterator<Item = Value>) -> Option<i64> {
    let answer = |l: &Value| l["type"] == "assistant" && l["isSidechain"] != true;
    let last = lines.filter(answer).last()?;
    let limit = last["isApiErrorMessage"] == true && last["error"] == "rate_limit";
    limit.then(|| last["quotaLimits"]["resetsAt"].as_i64())?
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
        assert_eq!(limit_until(&stores, "claude", "ID"), Some(reset + MARGIN_SECS));
        assert!(stores.last_write("claude", "ID").is_some_and(|at| at > 0));
        for (agent, id) in [("codex", "ID"), ("claude", ""), ("claude", "other")] {
            assert_eq!(limit_until(&stores, agent, id), None);
        }
        write(1000);
        assert_eq!(limit_until(&stores, "claude", "ID"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
