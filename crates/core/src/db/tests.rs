use super::*;

#[test]
fn migration_2_converts_old_options() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(MIGRATIONS[0]).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    // The test rows have no task.
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    conn.execute_batch(
        r#"INSERT INTO comments (task_id, author_kind, author, kind, body, options, created_at)
               VALUES (1, 'agent', 'claude', 'question', 'Use Postgres?', '["yes","no"]', 0),
                      (1, 'agent', 'claude', 'question', 'Why?', NULL, 0),
                      (1, 'human', 'human', 'answer', 'yes', NULL, 0);"#,
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let data: Vec<Option<String>> = conn
        .prepare("SELECT data FROM comments ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let q: Vec<crate::Question> = serde_json::from_str(data[0].as_deref().unwrap()).unwrap();
    assert_eq!(q[0].question, "Use Postgres?");
    assert_eq!(q[0].options[1].label, "no");
    assert!(!q[0].multi_select);
    let q: Vec<crate::Question> = serde_json::from_str(data[1].as_deref().unwrap()).unwrap();
    assert!(q[0].options.is_empty());
    assert_eq!(data[2], None);
}

#[test]
fn migration_42_keeps_a_saved_workflow_without_a_limit() {
    let mut conn = Connection::open_in_memory().unwrap();
    for sql in &MIGRATIONS[..41] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 41).unwrap();
    let saved = ["{}", r#"{"max_runs":3}"#, r#"{"max_minutes":30}"#, "bad"];
    for (i, text) in saved.iter().enumerate() {
        let sql = "INSERT INTO projects (key, name, position, workflow) VALUES (?1, 'x', ?1, ?2)";
        conn.execute(sql, rusqlite::params![i as i64, text]).unwrap();
    }
    migrate(&mut conn, |_| ()).unwrap();
    let mut stmt = conn.prepare("SELECT workflow FROM projects ORDER BY id").unwrap();
    let texts: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    let minutes: Vec<_> =
        texts.iter().map(|t| serde_json::from_str::<crate::Workflow>(t).ok().map(|w| w.max_minutes)).collect();
    assert_eq!(minutes, [Some(120), Some(0), Some(30), None]);
    assert_eq!(serde_json::from_str::<crate::Workflow>(&texts[1]).unwrap().max_runs, 3);
}

#[test]
fn migration_3_fills_status_at() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..2].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 2).unwrap();
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    conn.execute_batch(
        r#"INSERT INTO tasks (project_id, number, title, status, position, created_by, created_at, updated_at)
               VALUES (1, 1, 'old', 'doing', 1, 'human', 0, 123);"#,
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let status_at: i64 = conn.query_row("SELECT status_at FROM tasks WHERE id = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(status_at, 123);
}

#[test]
fn migration_19_keeps_only_the_file_name() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..18].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 18).unwrap();
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    conn.execute_batch(
        r#"INSERT INTO attachments (task_id, comment_id, file, name, mime, size, created_at) VALUES
               (1, NULL, '/Users/x/.kartaro/files/12-0.png', 'shot.png', 'image/png', 3, 0),
               (2, NULL, '/a/ab/abc/abc.png', 'abc.png', 'image/png', 3, 0),
               (3, NULL, 'plain.txt', 'plain.txt', 'text/plain', 3, 0);"#,
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let files: Vec<String> = conn
        .prepare("SELECT file FROM attachments ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(files, ["12-0.png", "abc.png", "plain.txt"]);
}

#[test]
fn migration_22_keeps_line_notes_on_one_line() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..21].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 21).unwrap();
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    conn.execute_batch(
        "INSERT INTO comments (task_id, author_kind, author, kind, body, created_at, path, line, side)
             VALUES (1, 'human', 'human', 'note', 'hi', 0, 'a.rs', 7, 'new');",
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let start: Option<i64> = conn.query_row("SELECT start_line FROM comments", [], |r| r.get(0)).unwrap();
    assert_eq!(start, None);
}

#[test]
fn migration_23_keeps_projects_and_tasks() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..22].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 22).unwrap();
    conn.execute_batch(
        "INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 0);
             INSERT INTO project_repos (project_id, remote) VALUES (1, 'github.com/a/b');
             INSERT INTO tasks (project_id, number, title, status, position, created_by, created_at, updated_at)
             VALUES (1, 1, 'old', 'todo', 1, 'human', 0, 0);",
    )
    .unwrap();
    // Only migration 23, because a later migration removes these columns.
    conn.execute_batch(MIGRATIONS[22]).unwrap();
    let (command, timeout): (String, i64) = conn
        .query_row("SELECT check_command, check_timeout_s FROM projects", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!((command.as_str(), timeout), ("", 300));
    let path: Option<String> = conn.query_row("SELECT path FROM project_repos", [], |r| r.get(0)).unwrap();
    assert_eq!(path, None);
    let parent: Option<i64> = conn.query_row("SELECT parent_id FROM tasks", [], |r| r.get(0)).unwrap();
    assert_eq!(parent, None);
}

#[test]
fn migration_24_renames_closed_to_archived() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..23].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 23).unwrap();
    conn.execute_batch(
        "INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 0);
             INSERT INTO tasks (id, project_id, number, title, status, position, created_by, created_at, updated_at)
             VALUES (1, 1, 1, 'old', 'closed', 1, 'human', 0, 0);
             INSERT INTO task_changes (task_id, field, old_value, new_value, actor_kind, actor_name, created_at)
             VALUES (1, 'status', 'done', 'closed', 'human', 'human', 0);",
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let status: String = conn.query_row("SELECT status FROM tasks", [], |r| r.get(0)).unwrap();
    assert_eq!(status, "archived");
    let new_value: String = conn.query_row("SELECT new_value FROM task_changes", [], |r| r.get(0)).unwrap();
    assert_eq!(new_value, "archived");
    assert!(conn.execute("UPDATE tasks SET status = 'closed'", []).is_err());
    conn.execute("UPDATE tasks SET status = 'done'", []).unwrap();
}

#[test]
fn migration_21_adds_code_rounds_and_keeps_comments() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..21].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 21).unwrap();
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    conn.execute_batch(
        "INSERT INTO comments (task_id, author_kind, author, kind, body, created_at) VALUES (1, 'human', 'human', 'note', 'hi', 0);",
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let (body, path): (String, Option<String>) =
        conn.query_row("SELECT body, path FROM comments", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((body.as_str(), path), ("hi", None));
    let rounds: i64 = conn.query_row("SELECT count(*) FROM code_rounds", [], |r| r.get(0)).unwrap();
    assert_eq!(rounds, 0);
}

#[test]
fn migration_5_adds_edited_at() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..4].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 4).unwrap();
    conn.pragma_update(None, "foreign_keys", false).unwrap();
    conn.execute_batch(
        r#"INSERT INTO comments (task_id, author_kind, author, kind, body, created_at)
               VALUES (1, 'human', 'human', 'note', 'hi', 0);"#,
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let edited_at: Option<i64> =
        conn.query_row("SELECT edited_at FROM comments WHERE id = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(edited_at, None);
}

#[test]
fn migration_37_adds_schedules_and_keeps_tasks() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..36].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 36).unwrap();
    conn.execute_batch(
        "INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 1);
             INSERT INTO tasks (project_id, number, title, status, position, created_by, created_at, updated_at)
             VALUES (1, 1, 'a', 'todo', 1, 'human', 0, 0);",
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let count =
        |table: &str| -> i64 { conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap() };
    assert_eq!((count("tasks"), count("schedules"), count("schedule_runs")), (1, 0, 0));
}

#[test]
fn migration_39_gives_a_conversation_its_project() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..38].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 38).unwrap();
    conn.execute_batch(
        "INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 1), (2, 'web', 'Web', 2);
             INSERT INTO tasks (id, project_id, number, title, status, position, created_by, created_at, updated_at)
             VALUES (1, 1, 1, 'a', 'todo', 1, 'human', 0, 0);
             INSERT INTO plans (id, project_id, goal, agent, state, created_at, updated_at) VALUES (5, 2, 'g', 'pi', 'x', 0, 0);
             INSERT INTO agent_sessions (id, plan_id, task_id, agent, session, folder, created_at, started_at, cost)
             VALUES (3, NULL, 1, 'pi', 's', '/', 7, 7, 0.5), (4, 5, NULL, 'pi', 't', '/', 8, 8, NULL);",
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let mut stmt = conn.prepare("SELECT id, project_id, kind, cost FROM agent_sessions ORDER BY id").unwrap();
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
    let rows: Vec<(i64, i64, String, Option<f64>)> = rows.map(Result::unwrap).collect();
    assert_eq!(rows, [(3, 1, "task".into(), Some(0.5)), (4, 2, "plan".into(), None)]);
}

#[test]
fn migration_38_gives_an_interval_a_start() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..37].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 37).unwrap();
    conn.execute_batch(
        r#"INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 1);
             INSERT INTO schedules (project_id, name, action, timing, next_at, catch_up, overlap, created_at, updated_at)
             VALUES (1, 'a', '{}', '{"every":24}', 500, 1, 0, 7, 7), (1, 'b', '{}', '{"every":2}', NULL, 1, 0, 7, 7),
                    (1, 'c', '{}', '{"once":9}', 9, 1, 0, 7, 7);"#,
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let mut rows = conn.prepare("SELECT timing FROM schedules ORDER BY id").unwrap();
    let timings: Vec<crate::Timing> = rows
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|text| serde_json::from_str(&text.unwrap()).unwrap())
        .collect();
    let every = |hours, start| crate::Timing::Every { hours, start };
    assert_eq!(timings, [every(24, 500), every(2, 7), crate::Timing::Once(9)]);
}

#[test]
fn migration_48_keeps_an_old_merge() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..47].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 47).unwrap();
    conn.execute_batch(
        r#"INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 1);
           INSERT INTO tasks (project_id, number, title, status, position, created_by, created_at, updated_at)
           VALUES (1, 1, 'old', 'done', 1, 'human', 0, 0);
           INSERT INTO merges (task_id, branch, branch_commit, target, merge_commit, kind, delete_branch, created_at)
           VALUES (1, 'work', 'abc', 'main', 'def', 'merge', 1, 0);"#,
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let row = conn
        .query_row("SELECT new_commit, revert_commit FROM merges", [], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })
        .unwrap();
    assert_eq!(row, (0, String::new()));
}

#[test]
fn migration_53_keeps_an_old_conversation() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..52].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", 52).unwrap();
    conn.execute_batch(
        r#"INSERT INTO projects (id, key, name, position) VALUES (1, 'api', 'API', 1);
           INSERT INTO agent_sessions (project_id, kind, agent, session, folder, created_at, started_at)
           VALUES (1, 'plan', 'claude', 'abc', '/repo', 0, 0);"#,
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let title: String = conn.query_row("SELECT title FROM agent_sessions", [], |r| r.get(0)).unwrap();
    assert_eq!(title, "");
}

#[test]
fn a_newer_database_is_an_error_and_does_not_change() {
    let mut conn = open_in_memory().unwrap();
    let newer = MIGRATIONS.len() as i64 + 1;
    conn.pragma_update(None, "user_version", newer).unwrap();
    let error = migrate(&mut conn, |_| ()).unwrap_err().to_string();
    assert!(error.contains(&format!("database version {newer} is newer than this kartaro")), "{error}");
    assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), newer);
}

#[test]
fn an_update_copies_the_database_before_the_migrations() {
    let home = std::env::temp_dir().join(format!("kartaro-update-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let path = home.join("kartaro.db");
    // A new database has nothing to copy.
    drop(open(&path).unwrap());
    assert!(backup::list(&path).unwrap().is_empty());
    std::fs::remove_file(&path).unwrap();

    let conn = Connection::open(&path).unwrap();
    for sql in &MIGRATIONS[..41] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 41).unwrap();
    conn.execute("INSERT INTO projects (key, name, position) VALUES ('api', 'x', 1)", []).unwrap();
    drop(conn);
    std::fs::create_dir_all(backup::dir(&path)).unwrap();
    for day in 1..=3 {
        std::fs::write(backup::dir(&path).join(format!("before-update-2020010{day}-000000-v9.db")), "old").unwrap();
    }

    drop(open(&path).unwrap());
    let names = backup::list(&path).unwrap();
    assert_eq!(names.len(), backup::KEEP_UPDATES);
    assert_eq!(names[0], "before-update-20200102-000000-v9");
    let name = names.last().unwrap();
    assert!(name.ends_with("-v41"), "{name}");
    let copy = Connection::open(backup::dir(&path).join(format!("{name}.db"))).unwrap();
    let version: i64 = copy.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    let projects: i64 = copy.query_row("SELECT count(*) FROM projects", [], |r| r.get(0)).unwrap();
    assert_eq!((version, projects), (41, 1));
    drop(copy);

    // No migration, no new copy. A restore of the old copy makes no copy in `backups/backups`.
    drop(open(&path).unwrap());
    assert_eq!(backup::list(&path).unwrap(), names);
    backup::restore(&path, name).unwrap();
    assert!(!backup::dir(&path).join("backups").exists());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_failed_copy_does_not_stop_an_update() {
    let home = std::env::temp_dir().join(format!("kartaro-update-fail-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let path = home.join("kartaro.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(MIGRATIONS[0]).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    drop(conn);
    std::fs::write(backup::dir(&path), "a file, not a folder").unwrap();
    let conn = open(&path).unwrap();
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version as usize, schema_version());
    drop(conn);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn migration_58_keeps_the_sandbox_off() {
    let mut conn = Connection::open_in_memory().unwrap();
    for sql in &MIGRATIONS[..57] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 57).unwrap();
    conn.execute("INSERT INTO projects (key, name, position) VALUES ('api', 'API', 1)", []).unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let text: String = conn.query_row("SELECT sandbox FROM projects", [], |r| r.get(0)).unwrap();
    assert_eq!(serde_json::from_str::<crate::SandboxSettings>(&text).unwrap(), Default::default());
}

#[test]
fn migration_63_keeps_a_pending_alert_for_the_command() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&MIGRATIONS[..62].join("\n")).unwrap();
    conn.execute_batch(
        "INSERT INTO alerts (key, kind, project, title, body, mark, created_at, attempts, next_try_at, state) VALUES \
         ('a', 'review', 'api', '', '', 0, 1, 2, 50, 'pending'), ('b', 'review', 'api', '', '', 0, 1, 1, 0, 'sent'), \
         ('c', 'review', 'api', '', '', 0, 1, 0, 0, 'seen')",
    )
    .unwrap();
    conn.execute_batch(MIGRATIONS[62]).unwrap();
    let deliveries: Vec<(i64, String, String, i64, i64)> = conn
        .prepare("SELECT alert_id, destination, state, attempts, next_try_at FROM alert_deliveries")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(deliveries, [(1, "command".into(), "pending".into(), 2, 50)]);
    // The other alerts stay, so their events do not send again.
    let alerts: i64 = conn.query_row("SELECT COUNT(*) FROM alerts", [], |r| r.get(0)).unwrap();
    assert_eq!(alerts, 3);
}

#[test]
fn a_card_from_before_the_reviewers_follows_the_project() {
    let conn = Connection::open_in_memory().unwrap();
    let last = MIGRATIONS.len() - 2;
    conn.execute_batch(&MIGRATIONS[..last].join("\n")).unwrap();
    conn.execute_batch(
        "INSERT INTO projects (key, name, position) VALUES ('api', 'API', 1); \
         INSERT INTO tasks (project_id, number, title, description, status, position, created_by, created_at, \
         updated_at, status_at) VALUES (1, 1, 't', '', 'todo', 1, 'human', 1, 1, 1)",
    )
    .unwrap();
    conn.execute_batch(&MIGRATIONS[last..].join("\n")).unwrap();
    let saved: Option<String> = conn.query_row("SELECT reviewers FROM tasks", [], |r| r.get(0)).unwrap();
    assert_eq!(saved, None);
}

#[test]
fn migration_86_moves_the_check_command_to_the_list() {
    let mut conn = Connection::open_in_memory().unwrap();
    let last = 86;
    conn.execute_batch(&MIGRATIONS[..last - 1].join("\n")).unwrap();
    conn.pragma_update(None, "user_version", (last - 1) as i64).unwrap();
    conn.execute_batch(
        "INSERT INTO projects (id, key, name, position, check_command, check_timeout_s)
         VALUES (1, 'with', 'With', 0, 'make check', 60),
                (2, 'without', 'Without', 1, '', 300);",
    )
    .unwrap();
    migrate(&mut conn, |_| ()).unwrap();
    let checks: Vec<(i64, i64, String, i64)> = conn
        .prepare("SELECT project_id, position, command, timeout_s FROM project_checks ORDER BY project_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(checks, [(1, 0, "make check".into(), 60)]);
    let columns: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('projects')")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(!columns.iter().any(|c| c == "check_command" || c == "check_timeout_s"), "{columns:?}");
    // Migration 87 gives the existing projects the sequential mode.
    let modes: Vec<String> = conn
        .prepare("SELECT check_mode FROM projects ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(modes, ["sequential", "sequential"]);
    // Migration 88 gives the existing projects the stop option for a failure.
    let options: Vec<String> = conn
        .prepare("SELECT check_on_failure FROM projects ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(options, ["stop", "stop"]);
}

#[test]
fn migration_94_keeps_the_last_merge_method() {
    let mut conn = Connection::open_in_memory().unwrap();
    for sql in &MIGRATIONS[..93] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 93).unwrap();
    let rows = [
        ("{}", r#"{"target":"main","kind":"squash"}"#),
        (r#"{"max_runs":3}"#, r#"{"target":"main","kind":"merge"}"#),
        ("{}", "{}"),
        ("bad", r#"{"kind":"squash"}"#),
        (r#"{"max_runs":3}"#, "bad"),
    ];
    for (i, (workflow, prefs)) in rows.iter().enumerate() {
        let sql = "INSERT INTO projects (key, name, position, workflow, merge_prefs) VALUES (?1, 'x', ?1, ?2, ?3)";
        conn.execute(sql, rusqlite::params![i as i64, workflow, prefs]).unwrap();
    }
    migrate(&mut conn, |_| ()).unwrap();
    let mut stmt = conn.prepare("SELECT workflow FROM projects ORDER BY id").unwrap();
    let texts: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    assert_eq!(serde_json::from_str::<crate::Workflow>(&texts[0]).unwrap().merge_kind, crate::merge::MergeKind::Squash);
    for (text, (old, _)) in texts.iter().zip(rows).skip(1) {
        assert_eq!(text, old);
    }
}
