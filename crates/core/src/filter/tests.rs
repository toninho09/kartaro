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
        [
            ("a b".into(), true, false),
            ("-c d".into(), true, true),
            ("tag:e f".into(), false, false),
            ("g".into(), false, false)
        ]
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
    for q in ["OR", "OR tag:a", "tag:a OR", "a OR OR b", "a OR sort:id", "sort:id OR a", "a sort:id OR b"] {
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

#[test]
fn a_minus_in_quotes_is_text() {
    let f = Filter::parse(r#""--force""#).unwrap();
    assert!(!f.sql.contains("NOT"), "{}", f.sql);
    assert_eq!(f.params, vec![Value::Text("%--force%".into())]);
    assert!(Filter::parse(r#"-"--force""#).unwrap().sql.contains("NOT"));
}

#[test]
fn the_menu_adds_and_removes_a_member() {
    let one = toggle_member("", "Ana");
    assert_eq!(one, "member:Ana");
    let two = toggle_member(&one, "Ana Maria");
    assert_eq!(two, r#"member:Ana OR member:"Ana Maria""#);
    assert_eq!(selected_members(&two), ["Ana", "Ana Maria"]);
    assert_eq!(toggle_member(&two, "Ana"), r#"member:"Ana Maria""#);
    assert_eq!(toggle_member(r#"member:"Ana Maria""#, "Ana Maria"), "");
    Filter::parse(&two).unwrap();
}

#[test]
fn the_menu_keeps_the_other_terms() {
    let query = r#"tag:a OR tag:b member:Bo "login page" -member:Cy sort:id"#;
    assert_eq!(selected_members(query), ["Bo"]);
    let added = toggle_member(query, "Ana");
    assert_eq!(added, r#"tag:a OR tag:b member:Bo OR member:Ana "login page" -member:Cy sort:id"#);
    assert_eq!(clear_members(&added), r#"tag:a OR tag:b "login page" -member:Cy sort:id"#);
    assert_eq!(toggle_member("is:open", "Ana"), "is:open member:Ana");
    // A group with another term, a negated term and a quoted text are not the selection.
    for other in ["member:Bo OR tag:a", "-member:Bo", r#""member:Bo""#, "member:Bo OR"] {
        assert!(selected_members(other).is_empty(), "{other}");
        assert_eq!(clear_members(other), other);
    }
}

#[test]
fn the_menu_makes_one_group_of_many_member_terms() {
    let query = "member:Ana tag:x member:Bo OR member:Ana member:";
    assert_eq!(selected_members(query), ["Ana", "Bo"]);
    assert_eq!(toggle_member(query, "Cy"), "member:Ana OR member:Bo OR member:Cy tag:x");
    assert_eq!(clear_members(query), "tag:x");
}
