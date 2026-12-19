//! GitHub-style search syntax. The GUI, the MCP server and the CLI use this parser.
//!
//! Examples: `tag:auth -status:done priority:<=P1 is:waiting login`.
//! The SQL uses the alias `t` for the `tasks` table.

use rusqlite::types::Value;

use crate::Error;
use crate::model::{Status, parse_date, parse_priority, parse_reference};

/// SQL that blocks a task while a task it waits on is not finished.
pub const WAITING_SQL: &str = "EXISTS (SELECT 1 FROM task_deps d JOIN tasks w ON w.id = d.waits_on_id \
     WHERE d.task_id = t.id AND w.status NOT IN ('done', 'closed'))";

/// The key of `sort:`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Updated,
    Created,
    Priority,
    Id,
}

/// The order of `sort:`: the key and the direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    pub key: SortKey,
    /// `true` means larger values first. For priority, `true` means P3 first.
    pub desc: bool,
}

/// A parsed filter: a SQL condition, its parameters and an optional order.
#[derive(Debug, Default)]
pub struct Filter {
    pub sql: String,
    pub params: Vec<Value>,
    pub order: Option<Order>,
}

impl Filter {
    /// Parses a query. An empty query matches all tasks.
    pub fn parse(query: &str) -> Result<Filter, Error> {
        let mut parts: Vec<String> = Vec::new();
        let mut params: Vec<Value> = Vec::new();
        let mut order = None;
        for raw in tokenize(query) {
            let (negate, token) = match raw.strip_prefix('-') {
                Some(rest) if !rest.is_empty() => (true, rest.to_string()),
                _ => (false, raw),
            };
            if let Some(value) = token.strip_prefix("sort:") {
                if negate {
                    return Err(Error::Invalid(format!(
                        "bad filter '-{token}': put '-' in the value, for example sort:-updated"
                    )));
                }
                order = Some(parse_order(value).ok_or_else(|| {
                    Error::Invalid(format!(
                        "bad filter '{token}': use sort:updated, sort:created, sort:priority or sort:id"
                    ))
                })?);
                continue;
            }
            let cond = term(&token, &mut params)?;
            parts.push(if negate { format!("NOT ({cond})") } else { cond });
        }
        let sql = if parts.is_empty() { "1".to_string() } else { parts.join(" AND ") };
        Ok(Filter { sql, params, order })
    }
}

/// Parses the value of `sort:`. A leading `-` reverses the default direction.
fn parse_order(value: &str) -> Option<Order> {
    let (reverse, name) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value),
    };
    let key = match name {
        "updated" => SortKey::Updated,
        "created" => SortKey::Created,
        "priority" => SortKey::Priority,
        "id" => SortKey::Id,
        _ => return None,
    };
    let default_desc = !matches!(key, SortKey::Priority);
    Some(Order { key, desc: default_desc != reverse })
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

/// The LIKE pattern for "contains `v`". Escapes `%` and `_`.
fn like(value: &str) -> String {
    format!("%{}%", value.replace('%', "\\%").replace('_', "\\_"))
}

/// The condition for `has:<value>` and `no:<value>`.
fn has_cond(value: &str) -> Option<&'static str> {
    Some(match value {
        "deps" => "EXISTS (SELECT 1 FROM task_deps d WHERE d.task_id = t.id)",
        "owner" => "t.owner IS NOT NULL",
        "priority" => "t.priority IS NOT NULL",
        "tags" => "EXISTS (SELECT 1 FROM task_tags g WHERE g.task_id = t.id)",
        "description" => "trim(t.description) != ''",
        _ => return None,
    })
}

fn term(token: &str, params: &mut Vec<Value>) -> Result<String, Error> {
    let Some((key, value)) = token.split_once(':') else {
        let p = push(params, Value::Text(like(token)));
        return Ok(format!("(t.title LIKE {p} ESCAPE '\\' OR t.description LIKE {p} ESCAPE '\\')"));
    };
    let bad = |what: &str| Error::Invalid(format!("bad filter '{token}': {what}"));
    Ok(match key {
        "title" => {
            let p = push(params, Value::Text(like(value)));
            format!("t.title LIKE {p} ESCAPE '\\'")
        }
        "description" => {
            let p = push(params, Value::Text(like(value)));
            format!("t.description LIKE {p} ESCAPE '\\'")
        }
        "comment" => {
            let p = push(params, Value::Text(like(value)));
            format!("EXISTS (SELECT 1 FROM comments c WHERE c.task_id = t.id AND c.body LIKE {p} ESCAPE '\\')")
        }
        "id" => match value.split_once('#') {
            Some(_) => {
                let (key, num) = parse_reference(value).map_err(|_| bad("use id:12 or id:api#12"))?;
                let pn = push(params, Value::Integer(num));
                let pk = push(params, Value::Text(key.to_string()));
                format!("(t.number = {pn} AND t.project_id = (SELECT id FROM projects WHERE key = {pk}))")
            }
            None => {
                let num: i64 = value.parse().map_err(|_| bad("use id:12 or id:api#12"))?;
                let p = push(params, Value::Integer(num));
                format!("t.number = {p}")
            }
        },
        "comments" => {
            let (op, v) = split_op(value);
            let num: i64 = v.parse().map_err(|_| bad("use a number, for example comments:>2"))?;
            let p = push(params, Value::Integer(num));
            format!("(SELECT count(*) FROM comments c WHERE c.task_id = t.id) {op} {p}")
        }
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
        "has" => has_cond(value)
            .ok_or_else(|| bad("use has:deps, has:owner, has:priority, has:tags or has:description"))?
            .to_string(),
        "no" => format!(
            "NOT ({})",
            has_cond(value).ok_or_else(|| bad("use no:deps, no:owner, no:priority, no:tags or no:description"))?
        ),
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

    #[test]
    fn text_and_id_qualifiers() {
        let f = Filter::parse(r#"title:login description:"old page" comment:blocked id:12"#).unwrap();
        assert!(f.sql.contains("t.title LIKE ?1 ESCAPE '\\'"));
        assert!(f.sql.contains("t.description LIKE ?2 ESCAPE '\\'"));
        assert!(f.sql.contains("c.body LIKE ?3 ESCAPE '\\'"));
        assert!(f.sql.contains("t.number = ?4"));
        assert_eq!(
            f.params,
            vec![
                Value::Text("%login%".into()),
                Value::Text("%old page%".into()),
                Value::Text("%blocked%".into()),
                Value::Integer(12)
            ]
        );

        let f = Filter::parse("id:api#12").unwrap();
        assert!(f.sql.contains("t.number = ?1"));
        assert!(f.sql.contains("projects WHERE key = ?2"));
        assert_eq!(f.params, vec![Value::Integer(12), Value::Text("api".into())]);
        assert!(Filter::parse("id:api#x").is_err());
        assert!(Filter::parse("id:abc").is_err());
    }

    #[test]
    fn comments_and_has_qualifiers() {
        let f = Filter::parse("comments:>2 comments:0").unwrap();
        assert!(f.sql.contains("(SELECT count(*) FROM comments c WHERE c.task_id = t.id) > ?1"));
        assert!(f.sql.contains("(SELECT count(*) FROM comments c WHERE c.task_id = t.id) = ?2"));
        assert_eq!(f.params, vec![Value::Integer(2), Value::Integer(0)]);
        assert!(Filter::parse("comments:x").is_err());

        let f = Filter::parse("has:tags -has:description no:deps no:owner").unwrap();
        assert!(f.sql.contains("EXISTS (SELECT 1 FROM task_tags g WHERE g.task_id = t.id)"));
        assert!(f.sql.contains("NOT (trim(t.description) != '')"));
        assert!(f.sql.contains("NOT (EXISTS (SELECT 1 FROM task_deps d WHERE d.task_id = t.id))"));
        assert!(f.sql.contains("NOT (t.owner IS NOT NULL)"));
        assert!(Filter::parse("no:nope").is_err());
    }

    #[test]
    fn sort_sets_order_without_sql() {
        let f = Filter::parse("tag:auth sort:updated").unwrap();
        assert!(f.sql.contains("g.tag = ?1"));
        assert_eq!(f.params.len(), 1);
        assert_eq!(f.order, Some(Order { key: SortKey::Updated, desc: true }));

        assert_eq!(Filter::parse("sort:-created").unwrap().order, Some(Order { key: SortKey::Created, desc: false }));
        assert_eq!(Filter::parse("sort:priority").unwrap().order, Some(Order { key: SortKey::Priority, desc: false }));
        assert_eq!(Filter::parse("sort:-priority").unwrap().order, Some(Order { key: SortKey::Priority, desc: true }));
        assert_eq!(Filter::parse("sort:id").unwrap().order, Some(Order { key: SortKey::Id, desc: true }));
        assert!(Filter::parse("sort:nope").is_err());
        assert!(Filter::parse("-sort:updated").is_err());
    }
}
