//! GitHub-style search syntax. The GUI, the MCP server and the CLI use this parser.
//!
//! Examples: `tag:auth -status:done priority:<=P1 is:waiting login`.
//! The SQL uses the alias `t` for the `tasks` table.

use rusqlite::types::Value;

use crate::Error;
use crate::model::{Status, parse_date, parse_priority};

/// SQL that blocks a task while a task it waits on is not finished.
pub const WAITING_SQL: &str = "EXISTS (SELECT 1 FROM task_deps d JOIN tasks w ON w.id = d.waits_on_id \
     WHERE d.task_id = t.id AND w.status NOT IN ('done', 'closed'))";

/// A parsed filter: a SQL condition and its parameters.
#[derive(Debug, Default)]
pub struct Filter {
    pub sql: String,
    pub params: Vec<Value>,
}

impl Filter {
    /// Parses a query. An empty query matches all tasks.
    pub fn parse(query: &str) -> Result<Filter, Error> {
        let mut parts: Vec<String> = Vec::new();
        let mut params: Vec<Value> = Vec::new();
        for raw in tokenize(query) {
            let (negate, token) = match raw.strip_prefix('-') {
                Some(rest) if !rest.is_empty() => (true, rest.to_string()),
                _ => (false, raw),
            };
            let cond = term(&token, &mut params)?;
            parts.push(if negate { format!("NOT ({cond})") } else { cond });
        }
        let sql = if parts.is_empty() { "1".to_string() } else { parts.join(" AND ") };
        Ok(Filter { sql, params })
    }
}

/// Splits on spaces. Double quotes keep spaces: `"login page"`, `tag:"needs review"`.
fn tokenize(query: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in query.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Splits `<=P1` into (`<=`, `P1`).
fn split_op(v: &str) -> (&'static str, &str) {
    for op in ["<=", ">=", "<", ">", "="] {
        if let Some(rest) = v.strip_prefix(op) {
            return (op, rest);
        }
    }
    ("=", v)
}

fn push(params: &mut Vec<Value>, v: Value) -> String {
    params.push(v);
    format!("?{}", params.len())
}

fn term(token: &str, params: &mut Vec<Value>) -> Result<String, Error> {
    let Some((key, value)) = token.split_once(':') else {
        let like = format!("%{}%", token.replace('%', "\\%").replace('_', "\\_"));
        let p = push(params, Value::Text(like));
        return Ok(format!("(t.title LIKE {p} ESCAPE '\\' OR t.description LIKE {p} ESCAPE '\\')"));
    };
    let bad = |what: &str| Error::Invalid(format!("bad filter '{token}': {what}"));
    Ok(match key {
        "tag" => {
            let p = push(params, Value::Text(value.to_string()));
            format!("EXISTS (SELECT 1 FROM task_tags g WHERE g.task_id = t.id AND g.tag = {p})")
        }
        "status" => {
            let mut list = Vec::new();
            for s in value.split(',') {
                let st = Status::parse(s)?;
                list.push(push(params, Value::Text(st.as_str().to_string())));
            }
            format!("t.status IN ({})", list.join(", "))
        }
        "priority" => {
            let (op, v) = split_op(value);
            let p = push(params, Value::Integer(parse_priority(v)? as i64));
            format!("COALESCE(t.priority, 2) {op} {p}")
        }
        "owner" => {
            let p = push(params, Value::Text(value.to_string()));
            format!("t.owner = {p}")
        }
        "project" => {
            let p = push(params, Value::Text(value.to_string()));
            format!("t.project_id = (SELECT id FROM projects WHERE key = {p})")
        }
        "created" | "updated" => {
            let (op, v) = split_op(value);
            let ts = parse_date(v).ok_or_else(|| bad("use a date like 2026-01-31"))?;
            let column = if key == "created" { "t.created_at" } else { "t.updated_at" };
            // `created:2026-01-31` means "that day".
            if op == "=" {
                let a = push(params, Value::Integer(ts));
                let b = push(params, Value::Integer(ts + 86_400));
                format!("({column} >= {a} AND {column} < {b})")
            } else {
                let p = push(params, Value::Integer(ts));
                format!("{column} {op} {p}")
            }
        }
        "is" => match value {
            "waiting" => WAITING_SQL.to_string(),
            "human" => "t.human_only = 1".to_string(),
            "open" => "t.status NOT IN ('done', 'closed')".to_string(),
            "finished" => "t.status IN ('done', 'closed')".to_string(),
            _ => return Err(bad("use is:waiting, is:human, is:open, is:finished or is:mine")),
        },
        "has" => match value {
            "deps" => "EXISTS (SELECT 1 FROM task_deps d WHERE d.task_id = t.id)".to_string(),
            "owner" => "t.owner IS NOT NULL".to_string(),
            "priority" => "t.priority IS NOT NULL".to_string(),
            _ => return Err(bad("use has:deps, has:owner or has:priority")),
        },
        _ => return Err(bad("unknown qualifier")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_matches_all() {
        let f = Filter::parse("  ").unwrap();
        assert_eq!(f.sql, "1");
        assert!(f.params.is_empty());
    }

    #[test]
    fn combines_terms() {
        let f = Filter::parse(r#"tag:auth -status:done,closed priority:<=P1 "login page""#).unwrap();
        assert!(f.sql.contains("g.tag = ?1"));
        assert!(f.sql.contains("NOT (t.status IN (?2, ?3))"));
        assert!(f.sql.contains("COALESCE(t.priority, 2) <= ?4"));
        assert!(f.sql.contains("t.title LIKE ?5"));
        assert_eq!(f.params.len(), 5);
    }

    #[test]
    fn rejects_unknown() {
        assert!(Filter::parse("foo:bar").is_err());
        assert!(Filter::parse("status:nope").is_err());
        assert!(Filter::parse("created:yesterday").is_err());
    }
}
