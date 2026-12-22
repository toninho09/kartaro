//! GitHub-style search syntax. The GUI, the MCP server and the CLI use this parser.
//!
//! Examples: `tag:auth -status:done priority:<=P1 is:waiting login`.
//! The SQL uses the alias `t` for the `tasks` table.

use rusqlite::types::Value;

use crate::Error;
use crate::model::{Status, now, parse_date, parse_priority, parse_reference};
use crate::workflow::RunState;

/// SQL that blocks a task while a task it waits on or one of its subtasks (P-30) is not finished.
pub const WAITING_SQL: &str = "(EXISTS (SELECT 1 FROM task_deps d JOIN tasks w ON w.id = d.waits_on_id \
     WHERE d.task_id = t.id AND w.status NOT IN ('done', 'archived')) \
     OR EXISTS (SELECT 1 FROM tasks sub WHERE sub.parent_id = t.id AND sub.status NOT IN ('done', 'archived')))";

/// The word between two terms that makes one of them sufficient (P-54).
const OR: &str = "OR";

/// The cost of the runs and "Run agent" of a card, in 1/10000 of a dollar. NULL: not known.
const COST_SQL: &str = "(SELECT CAST(ROUND(SUM(s.cost) * 10000) AS INTEGER) FROM agent_sessions s \
     WHERE s.task_id = t.id OR s.run_id IN (SELECT r.id FROM runs r WHERE r.task_id = t.id))";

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
        // Each group is true when one of its terms is true.
        let mut groups: Vec<Vec<String>> = Vec::new();
        let mut joins = false;
        let mut params: Vec<Value> = Vec::new();
        let mut order = None;
        let bad_or = || Error::Invalid("bad filter 'OR': put it between two terms, for example tag:a OR tag:b".into());
        for (raw, literal) in tokenize(query) {
            if raw == OR && !literal {
                if joins || groups.is_empty() {
                    return Err(bad_or());
                }
                joins = true;
                continue;
            }
            let (negate, token) = match raw.strip_prefix('-') {
                Some(rest) if !rest.is_empty() => (true, rest.to_string()),
                _ => (false, raw),
            };
            if !literal && let Some(value) = token.strip_prefix("sort:") {
                if joins {
                    return Err(bad_or());
                }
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
            let cond = term(&token, literal, &mut params)?;
            // A NULL column gives a NULL condition. COALESCE makes it false, so `-owner:x` keeps tasks with no owner.
            let cond = if negate { format!("NOT COALESCE(({cond}), 0)") } else { cond };
            match groups.last_mut().filter(|_| joins) {
                Some(group) => group.push(cond),
                None => groups.push(vec![cond]),
            }
            joins = false;
        }
        if joins {
            return Err(bad_or());
        }
        let group = |g: Vec<String>| if g.len() == 1 { g.concat() } else { format!("({})", g.join(" OR ")) };
        let parts: Vec<String> = groups.into_iter().map(group).collect();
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

/// Splits a query into its terms at spaces. Double quotes keep spaces: `"login page"`,
/// `tag:"needs review"`. The terms keep their quotes, so the GUI can join them again.
pub fn terms(query: &str) -> Vec<String> {
    let mut quoted = false;
    query
        .split(|c: char| {
            quoted ^= c == '"';
            c.is_whitespace() && !quoted
        })
        .filter(|term| !term.is_empty())
        .map(str::to_string)
        .collect()
}

/// The terms of a query, with the terms that `OR` joins in one text: `tag:a OR tag:b`.
pub fn groups(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut joins = false;
    for term in terms(query) {
        let or = term == OR;
        match out.last_mut().filter(|_| or || joins) {
            Some(last) => *last += &format!(" {term}"),
            None => out.push(term),
        }
        joins = or;
    }
    out
}

/// The terms without their quotes. `true` marks literal text: a term that starts with a quote.
fn tokenize(query: &str) -> Vec<(String, bool)> {
    terms(query)
        .into_iter()
        .map(|term| (term.replace('"', ""), term.strip_prefix('-').unwrap_or(&term).starts_with('"')))
        .filter(|(text, _)| !text.is_empty())
        .collect()
}

/// Splits `a..b` into its two sides. An open side is `None`: `..3` gives `(None, Some("3"))`.
/// `None` when `value` has no `..`.
fn split_range(value: &str) -> Option<(Option<&str>, Option<&str>)> {
    let (a, b) = value.split_once("..")?;
    Some(((!a.is_empty()).then_some(a), (!b.is_empty()).then_some(b)))
}

/// The SQL of the inclusive range `a..b` of `value` on `expr`, or `None` when `value` has no `..`.
/// A side is absent in `..3` and `3..`. `parse` converts a side to a number. `last` gives the
/// bound of the end: a number is `<=`, a day is `<` the next day. `hint` is the error text.
fn range_sql(
    expr: &str,
    value: &str,
    params: &mut Vec<Value>,
    parse: impl Fn(&str) -> Option<i64>,
    last: impl Fn(i64) -> (i64, &'static str),
    hint: &str,
) -> Result<Option<String>, Error> {
    let Some((a, b)) = split_range(value) else { return Ok(None) };
    if a.is_none() && b.is_none() {
        return Err(Error::Invalid(hint.into()));
    }
    let mut conds = Vec::new();
    for (i, side) in [a, b].into_iter().enumerate() {
        let Some(side) = side else { continue };
        let (n, op) = match i {
            0 => (parse(side).ok_or_else(|| Error::Invalid(hint.into()))?, ">="),
            _ => last(parse(side).ok_or_else(|| Error::Invalid(hint.into()))?),
        };
        conds.push(format!("{expr} {op} {}", push(params, Value::Integer(n))));
    }
    Ok(Some(format!("({})", conds.join(" AND "))))
}

/// An age in seconds: `12h`, `7d` or `2w`.
fn parse_age(v: &str) -> Option<i64> {
    let (number, secs) =
        [("h", 3600), ("d", 86_400), ("w", 604_800)].into_iter().find_map(|(u, s)| Some((v.strip_suffix(u)?, s)))?;
    number.parse::<u32>().ok().map(|n| i64::from(n) * secs)
}

/// The SQL of an age on `column` (P-54): `<7d` or `7d` is less than 7 days ago, `>7d` is more, and
/// `1d..7d` is between them. `None` when `value` has no age.
fn age_sql(column: &str, value: &str, params: &mut Vec<Value>) -> Option<String> {
    let now = now();
    let mut limit = |op: &str, age: i64| format!("{column} {op} {}", push(params, Value::Integer(now - age)));
    if let Some((a, b)) = split_range(value) {
        let (young, old) = (a.map(parse_age), b.map(parse_age));
        if matches!(young, Some(None)) || matches!(old, Some(None)) || (a.is_none() && b.is_none()) {
            return None;
        }
        let conds = [young.flatten().map(|a| limit("<=", a)), old.flatten().map(|a| limit(">=", a))];
        return Some(format!("({})", conds.into_iter().flatten().collect::<Vec<_>>().join(" AND ")));
    }
    let (op, v) = split_op(value);
    // An older time is a smaller number, so the operator turns around.
    let op = match op {
        "<" => ">",
        ">" => "<",
        ">=" => "<=",
        _ => ">=",
    };
    parse_age(v).map(|age| limit(op, age))
}

/// Dollars in 1/10000: `2` or `0.25`.
fn parse_dollars(v: &str) -> Option<i64> {
    let plain = v.starts_with(|c: char| c.is_ascii_digit()) && v.chars().all(|c| c.is_ascii_digit() || c == '.');
    v.parse::<f64>().ok().filter(|_| plain).map(|n| (n * 10_000.).round() as i64)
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

/// The LIKE pattern for "contains `v`". Escapes `\`, `%` and `_`.
fn like(value: &str) -> String {
    format!("%{}%", value.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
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

fn term(token: &str, literal: bool, params: &mut Vec<Value>) -> Result<String, Error> {
    let qualifier = token.split_once(':').filter(|(key, value)| {
        !literal && !value.starts_with("//") && key.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
    });
    let Some((key, value)) = qualifier else {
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
        "id" => {
            let number = |v: &str| v.parse::<i64>().ok();
            let inclusive = |n: i64| (n, "<=");
            if let Some(sql) = range_sql("t.number", value, params, number, inclusive, "use id:1..10")? {
                sql
            } else {
                match value.split_once('#') {
                    Some(_) => {
                        let (key, num) = parse_reference(value).map_err(|_| bad("use id:12 or id:api#12"))?;
                        let pn = push(params, Value::Integer(num));
                        let pk = push(params, Value::Text(key.trim().to_lowercase()));
                        format!("(t.number = {pn} AND t.project_id = (SELECT id FROM projects WHERE key = {pk}))")
                    }
                    None => {
                        let num: i64 = value.parse().map_err(|_| bad("use id:12 or id:api#12"))?;
                        let p = push(params, Value::Integer(num));
                        format!("t.number = {p}")
                    }
                }
            }
        }
        "comments" => {
            let count = "(SELECT count(*) FROM comments c WHERE c.task_id = t.id)";
            let number = |v: &str| v.parse::<i64>().ok();
            let inclusive = |n: i64| (n, "<=");
            if let Some(sql) = range_sql(count, value, params, number, inclusive, "use comments:1..3")? {
                sql
            } else {
                let (op, v) = split_op(value);
                let num: i64 = v.parse().map_err(|_| bad("use a number, for example comments:>2"))?;
                let p = push(params, Value::Integer(num));
                format!("{count} {op} {p}")
            }
        }
        "cost" => {
            let hint = "use dollars, for example cost:>2 or cost:1..5";
            if let Some(sql) = range_sql(COST_SQL, value, params, parse_dollars, |n| (n, "<="), hint)? {
                sql
            } else {
                let (op, v) = split_op(value);
                let n = parse_dollars(v).ok_or_else(|| bad(hint))?;
                format!("{COST_SQL} {op} {}", push(params, Value::Integer(n)))
            }
        }
        "run" => {
            let mut list = Vec::new();
            for s in value.split(',') {
                list.push(push(params, Value::Text(RunState::parse(s)?.as_str().into())));
            }
            format!(
                "(SELECT r.state FROM runs r WHERE r.task_id = t.id ORDER BY r.id DESC LIMIT 1) IN ({})",
                list.join(", ")
            )
        }
        "tag" => {
            // Tags are stored in lowercase.
            let p = push(params, Value::Text(value.to_lowercase()));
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
            let level = |v: &str| parse_priority(v).ok().map(|p| p as i64);
            let inclusive = |n: i64| (n, "<=");
            if let Some(sql) =
                range_sql("COALESCE(t.priority, 2)", value, params, level, inclusive, "use priority:P0..P1")?
            {
                sql
            } else {
                let (op, v) = split_op(value);
                let p = push(params, Value::Integer(parse_priority(v)? as i64));
                format!("COALESCE(t.priority, 2) {op} {p}")
            }
        }
        "owner" => {
            let p = push(params, Value::Text(value.to_string()));
            format!("t.owner = {p}")
        }
        "parent" => {
            // The subtasks of one task (P-30), for example parent:api#3.
            let (key, num) = parse_reference(value).map_err(|_| bad("use parent:api#3"))?;
            let pn = push(params, Value::Integer(num));
            let pk = push(params, Value::Text(key.trim().to_lowercase()));
            format!(
                "t.parent_id = (SELECT pt.id FROM tasks pt JOIN projects pp ON pp.id = pt.project_id \
                 WHERE pt.number = {pn} AND pp.key = {pk})"
            )
        }
        "project" => {
            let p = push(params, Value::Text(value.trim().to_lowercase()));
            format!("t.project_id = (SELECT id FROM projects WHERE key = {p})")
        }
        "created" | "updated" => {
            let column = if key == "created" { "t.created_at" } else { "t.updated_at" };
            // The end covers the whole day.
            let day_end = |ts: i64| (ts + 86_400, "<");
            if let Some(sql) = age_sql(column, value, params) {
                sql
            } else if let Some(sql) =
                range_sql(column, value, params, parse_date, day_end, "use a date range like 2026-01-01..2026-01-31")?
            {
                sql
            } else {
                let (op, v) = split_op(value);
                let ts = parse_date(v).ok_or_else(|| bad("use a date like 2026-01-31 or an age like <7d"))?;
                // A date means the whole day: `created:2026-01-31` is "that day",
                // `<=` includes the day and `>` starts at the next day.
                match op {
                    "=" => {
                        let a = push(params, Value::Integer(ts));
                        let b = push(params, Value::Integer(ts + 86_400));
                        format!("({column} >= {a} AND {column} < {b})")
                    }
                    "<=" => format!("{column} < {}", push(params, Value::Integer(ts + 86_400))),
                    ">" => format!("{column} >= {}", push(params, Value::Integer(ts + 86_400))),
                    _ => format!("{column} {op} {}", push(params, Value::Integer(ts))),
                }
            }
        }
        "is" => match value {
            "waiting" => WAITING_SQL.to_string(),
            "human" => "t.human_only = 1".to_string(),
            "open" => "t.status NOT IN ('done', 'archived')".to_string(),
            "finished" => "t.status IN ('done', 'archived')".to_string(),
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
    fn splits_terms_with_quotes() {
        assert!(terms("   ").is_empty());
        assert_eq!(terms("  tag:api   status:todo "), ["tag:api", "status:todo"]);
        assert_eq!(terms(r#"tag:"needs review" owner:me"#), [r#"tag:"needs review""#, "owner:me"]);
        assert_eq!(terms(r#"a "b c"#), ["a", r#""b c"#]);
        assert_eq!(
            tokenize(r#""a b" -"c d" tag:"e f" "" g"#),
            [("a b".into(), true), ("-c d".into(), true), ("tag:e f".into(), false), ("g".into(), false)]
        );
    }

    #[test]
    fn combines_terms() {
        let f = Filter::parse(r#"tag:auth -status:done,archived priority:<=P1 "login page""#).unwrap();
        assert!(f.sql.contains("g.tag = ?1"));
        assert!(f.sql.contains("NOT COALESCE((t.status IN (?2, ?3)), 0)"));
        assert!(f.sql.contains("COALESCE(t.priority, 2) <= ?4"));
        assert!(f.sql.contains("t.title LIKE ?5"));
        assert_eq!(f.params.len(), 5);
    }

    #[test]
    fn like_escapes_wildcards() {
        assert_eq!(like("a%b"), r"%a\%b%");
        assert_eq!(like("a_b"), r"%a\_b%");
        assert_eq!(like(r"a\b"), r"%a\\b%");
    }

    #[test]
    fn colons_in_literal_text_are_not_qualifiers() {
        for (query, expected) in
            [("12:30", "12:30"), ("https://example.com", "https://example.com"), ("\"tag:bug\"", "tag:bug")]
        {
            let filter = Filter::parse(query).unwrap();
            assert_eq!(filter.params, vec![Value::Text(format!("%{expected}%"))]);
            assert!(filter.sql.contains("t.title LIKE"));
        }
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
    fn parent_qualifier() {
        let f = Filter::parse("parent:API#3").unwrap();
        assert!(f.sql.contains("t.parent_id = "), "{}", f.sql);
        assert_eq!(f.params, vec![Value::Integer(3), Value::Text("api".into())]);
        assert!(Filter::parse("parent:3").is_err());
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
        assert!(f.sql.contains("NOT COALESCE((trim(t.description) != ''), 0)"));
        assert!(f.sql.contains("NOT (EXISTS (SELECT 1 FROM task_deps d WHERE d.task_id = t.id))"));
        assert!(f.sql.contains("NOT (t.owner IS NOT NULL)"));
        assert!(Filter::parse("no:nope").is_err());
    }

    #[test]
    fn ranges_are_inclusive_and_accept_open_sides() {
        let f = Filter::parse("id:1..10 comments:1..3 priority:P0..P1").unwrap();
        assert!(f.sql.contains("(t.number >= ?1 AND t.number <= ?2)"));
        assert!(f.sql.contains("(SELECT count(*) FROM comments c WHERE c.task_id = t.id) >= ?3"));
        assert!(f.sql.contains("(SELECT count(*) FROM comments c WHERE c.task_id = t.id) <= ?4"));
        assert!(f.sql.contains("(COALESCE(t.priority, 2) >= ?5 AND COALESCE(t.priority, 2) <= ?6)"));
        assert_eq!(
            f.params,
            vec![
                Value::Integer(1),
                Value::Integer(10),
                Value::Integer(1),
                Value::Integer(3),
                Value::Integer(0),
                Value::Integer(1)
            ]
        );

        // A date is a whole day: `<=` includes the day, `>` starts at the next day.
        let day = parse_date("2026-01-31").unwrap();
        let f = Filter::parse("created:<=2026-01-31 created:>2026-01-31 created:<2026-01-31").unwrap();
        assert_eq!(f.sql, "t.created_at < ?1 AND t.created_at >= ?2 AND t.created_at < ?3");
        assert_eq!(f.params, vec![Value::Integer(day + 86_400), Value::Integer(day + 86_400), Value::Integer(day)]);

        let f = Filter::parse("created:2026-01-01..2026-01-31 updated:..2026-02-01").unwrap();
        let start = parse_date("2026-01-01").unwrap();
        let end = parse_date("2026-01-31").unwrap() + 86_400;
        let feb = parse_date("2026-02-01").unwrap() + 86_400;
        assert!(f.sql.contains("(t.created_at >= ?1 AND t.created_at < ?2)"));
        assert!(f.sql.contains("(t.updated_at < ?3)"));
        assert_eq!(f.params, vec![Value::Integer(start), Value::Integer(end), Value::Integer(feb)]);

        let f = Filter::parse("id:..3 priority:P1.. comments:3..").unwrap();
        assert!(f.sql.contains("(t.number <= ?1)"));
        assert!(f.sql.contains("(COALESCE(t.priority, 2) >= ?2)"));
        assert!(f.sql.contains("(SELECT count(*) FROM comments c WHERE c.task_id = t.id) >= ?3"));
        assert_eq!(f.params, vec![Value::Integer(3), Value::Integer(1), Value::Integer(3)]);
    }

    #[test]
    fn ranges_reject_empty_and_combined_operators() {
        for q in [
            "id:..",
            "comments:..",
            "priority:..",
            "created:..",
            "comments:>1..3",
            "priority:>=P0..P2",
            "created:>2026-01-01..2026-01-31",
            "updated:2026-01-01..<2026-02-01",
            "id:1..>3",
        ] {
            assert!(Filter::parse(q).is_err(), "{q}");
        }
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

    #[test]
    fn or_joins_the_two_terms_next_to_it() {
        let f = Filter::parse("tag:a OR -tag:b OR tag:c is:open").unwrap();
        let tag = |n| format!("EXISTS (SELECT 1 FROM task_tags g WHERE g.task_id = t.id AND g.tag = ?{n})");
        let open = "t.status NOT IN ('done', 'archived')";
        assert_eq!(f.sql, format!("({} OR NOT COALESCE(({}), 0) OR {}) AND {open}", tag(1), tag(2), tag(3)));
        for q in ["OR", "OR tag:a", "tag:a OR", "a OR OR b", "a OR sort:id", "sort:id OR a"] {
            assert!(Filter::parse(q).is_err(), "{q}");
        }
        // Small letters and quotes are text.
        assert_eq!(Filter::parse("a or b").unwrap().params.len(), 3);
        assert_eq!(Filter::parse(r#"a "OR" b"#).unwrap().params.len(), 3);
        assert_eq!(groups(r#"x tag:a OR tag:"b c" OR d y"#), ["x", r#"tag:a OR tag:"b c" OR d"#, "y"]);
        assert_eq!(groups("OR a OR"), ["OR a OR"]);
    }

    #[test]
    fn an_age_turns_the_operator_around() {
        let check = |q: &str, sql: &str, ages: &[i64]| {
            let f = Filter::parse(q).unwrap();
            assert_eq!(f.sql, sql, "{q}");
            for (p, age) in f.params.iter().zip(ages) {
                let Value::Integer(at) = p else { panic!("{p:?}") };
                assert!((now() - age - at).abs() <= 2, "{q}");
            }
        };
        check("updated:<7d", "t.updated_at > ?1", &[7 * 86_400]);
        check("updated:7d", "t.updated_at >= ?1", &[7 * 86_400]);
        check("created:>2w", "t.created_at < ?1", &[14 * 86_400]);
        check("created:>=12h", "t.created_at <= ?1", &[12 * 3600]);
        check("updated:1d..7d", "(t.updated_at <= ?1 AND t.updated_at >= ?2)", &[86_400, 7 * 86_400]);
        check("updated:..7d", "(t.updated_at >= ?1)", &[7 * 86_400]);
        for q in ["updated:<7x", "updated:-7d", "updated:1d..2026-01-01", "updated:<é"] {
            assert!(Filter::parse(q).is_err(), "{q}");
        }
    }

    #[test]
    fn cost_and_run_qualifiers() {
        let f = Filter::parse("cost:>2 cost:0.5..1.25 run:failed,queued").unwrap();
        let n = Value::Integer;
        let text = |s: &str| Value::Text(s.into());
        assert_eq!(f.params, [n(20_000), n(5_000), n(12_500), text("failed"), text("queued")]);
        for q in ["cost:x", "cost:-1", "cost:inf", "cost:", "run:nope"] {
            assert!(Filter::parse(q).is_err(), "{q}");
        }
    }
}
