use super::*;
use crate::config::default_command;

#[test]
fn the_commands_start_and_continue_a_conversation() {
    let start = |agent, mode| start_command(agent, &default_command(agent, mode), "ID");
    let resume = |agent, mode| resume_command(agent, &default_command(agent, mode), mode, "ID");
    use RunMode::{Headless, Kartaro};
    assert_eq!(start("claude", Kartaro).unwrap(), "claude --session-id ID {prompt}");
    assert_eq!(start("pi", Headless).unwrap(), "pi --session-id ID -p {prompt}");
    assert_eq!(start("opencode", Headless), None);
    assert_eq!(resume("claude", Headless).unwrap(), "claude --resume ID -p {prompt}");
    assert_eq!(resume("pi", Kartaro).unwrap(), "pi --session-id ID {prompt}");
    assert_eq!(resume("agy", Kartaro).unwrap(), "agy --conversation ID -i {prompt}");
    assert_eq!(resume("opencode", Headless).unwrap(), "opencode run --session ID {prompt}");
    assert_eq!(resume("opencode", Kartaro).unwrap(), "opencode run -i --session ID {prompt}");
    assert_eq!(resume("codex", Kartaro).unwrap(), "codex resume ID {prompt}");
    assert_eq!(resume("codex", Headless).unwrap(), "codex exec resume ID {prompt}");
    assert_eq!(start("cursor-agent", Headless).unwrap(), "cursor-agent --new-session-id ID -p --trust {prompt}");
    assert_eq!(resume("cursor-agent", Kartaro).unwrap(), "cursor-agent --resume ID {prompt}");
    assert_eq!(start("gemini", Headless).unwrap(), "gemini --session-id ID -p {prompt}");
    assert_eq!(resume("gemini", Headless).unwrap(), "gemini --resume ID -p {prompt}");
    assert_eq!(start("copilot", Kartaro).unwrap(), "copilot --session-id ID -i {prompt}");
    assert_eq!(resume("copilot", Headless).unwrap(), "copilot --resume=ID --allow-tool=kartaro -p {prompt}");
    assert_eq!(start("junie", Headless), None);
    assert_eq!(resume("junie", Headless).unwrap(), "junie --session-id ID --task {prompt}");
    assert_eq!(resume("junie", Kartaro).unwrap(), "junie --resume --session-id ID --prompt {prompt}");
    assert_eq!(start("grok", Headless).unwrap(), "grok --session-id ID --allow mcp__kartaro -p {prompt}");
    assert_eq!(resume("grok", Kartaro).unwrap(), "grok --resume ID {prompt}");
    assert_eq!(start_command("grok", "grok -c {prompt}", "ID"), None);
    assert_eq!(start("commandcode", Kartaro), None);
    assert_eq!(resume("commandcode", Headless).unwrap(), "commandcode --resume ID -p {prompt}");
    assert_eq!(resume_command("commandcode", "commandcode -c {prompt}", Kartaro, "ID"), None);
    assert_eq!(resume("aider", Kartaro), None);
    let old = "opencode run -i --session ID --agent r {prompt}";
    assert_eq!(opencode_2_resume(old), "opencode mini --session ID --agent r --prompt {prompt}");
    let mini = "opencode mini --session ID --prompt {prompt}";
    assert_eq!(opencode_2_resume(mini), mini);
}

#[test]
fn a_command_of_the_user_keeps_its_text() {
    let start = |text| start_command("claude", text, "ID");
    assert_eq!(
        start("/opt/claude --model 'a  b' {prompt}").unwrap(),
        "/opt/claude --session-id ID --model 'a  b' {prompt}"
    );
    for text in ["env A=1 claude {prompt}", "claude --resume=x {prompt}", "claude -c {prompt}", "claude"] {
        assert_eq!(start(text), None, "{text}");
    }
    assert_eq!(resume_command("opencode", "opencode {prompt}", RunMode::Kartaro, "ID"), None);
}

#[test]
fn a_model_goes_into_the_command() {
    use RunMode::{Headless, Kartaro};
    let with_model = |agent: &str, text: &str, model: &str| {
        with_options(text, &AgentChoice { model: model.into(), ..AgentChoice::of(agent) })
    };
    let with = |agent, mode| with_model(agent, &default_command(agent, mode), "a/b").unwrap();
    assert_eq!(with("claude", Kartaro), "claude --model a/b {prompt}");
    assert_eq!(with("codex", Headless), "codex exec --model a/b {prompt}");
    assert_eq!(with("opencode", Kartaro), "opencode --model a/b --prompt {prompt}");
    assert_eq!(with("opencode", Headless), "opencode run --model a/b {prompt}");
    let resume = |agent, mode| resume_command(agent, &with(agent, mode), mode, "ID").unwrap();
    assert_eq!(resume("opencode", Kartaro), "opencode run -i --session ID --model a/b {prompt}");
    assert_eq!(resume("codex", Headless), "codex exec --model a/b resume ID {prompt}");
    // The model of the user's command goes away.
    for (text, new) in [
        ("claude --model old -p {prompt}", "claude --model x[1m] -p {prompt}".replace("x[1m]", "'x[1m]'")),
        ("claude --model=old {prompt}", "claude --model='x[1m]' {prompt}".into()),
    ] {
        assert_eq!(with_model("claude", text, "x[1m]").unwrap(), new);
    }
    assert_eq!(with_model("fake", "sh fake {prompt}", "").unwrap(), "sh fake {prompt}");
    assert!(with_model("fake", "fake {prompt}", "x").is_err());
    assert!(with_model("claude", "env A=1 claude {prompt}", "x").is_err());
}

#[test]
fn the_effort_and_the_profile_go_into_the_command() {
    use RunMode::{Headless, Kartaro};
    let choice = |agent: &str, profile: &str, model: &str, effort: &str| AgentChoice {
        agent: agent.into(),
        model: model.into(),
        effort: effort.into(),
        profile: profile.into(),
        member: None,
    };
    let with = |c: AgentChoice, mode| with_options(&default_command(&c.agent, mode), &c);
    for (c, mode, text) in [
        (
            choice("claude", "rev", "opus", "high"),
            Headless,
            "claude --agent rev --model opus --effort high -p {prompt}",
        ),
        (choice("agy", "", "", "none"), Kartaro, "agy --effort none -i {prompt}"),
        (choice("pi", "", "", "off"), Kartaro, "pi --thinking off {prompt}"),
        (choice("commandcode", "", "a/b", "low"), Headless, "commandcode --model a/b --effort low -p {prompt}"),
        (
            choice("copilot", "rev", "gpt-6", "low"),
            Kartaro,
            "copilot --agent rev --model gpt-6 --reasoning-effort low -i {prompt}",
        ),
        (
            choice("junie", "rev", "gpt-6", "low"),
            Headless,
            "junie --agent rev --model gpt-6 --effort low --task {prompt}",
        ),
        (choice("grok", "rev", "grok-4.7", "low"), Kartaro, "grok --agent rev --model grok-4.7 --effort low {prompt}"),
        (choice("codex", "", "", "high"), Headless, "codex exec -c model_reasoning_effort=high {prompt}"),
        (choice("opencode", "review", "", ""), Kartaro, "opencode --agent review --prompt {prompt}"),
        (choice("opencode", "review", "", "max"), Headless, "opencode run --agent review --variant max {prompt}"),
    ] {
        assert_eq!(with(c, mode).unwrap(), text);
    }
    let open = with(choice("opencode", "review", "", ""), Kartaro).unwrap();
    assert_eq!(
        resume_command("opencode", &open, Kartaro, "ID").unwrap(),
        "opencode run -i --session ID --agent review {prompt}"
    );
    for c in [choice("opencode", "", "", "max"), choice("gemini", "", "", "low"), choice("pi", "x", "", "")] {
        assert!(with(c.clone(), Kartaro).is_err(), "{c:?}");
    }
    // The old value goes away.
    let old = "codex -c model_reasoning_effort=low {prompt}";
    assert_eq!(with_options(old, &choice("codex", "", "", "high")).unwrap(), old.replace("low", "high"));

    // The command of a custom agent has fields for the options.
    let text = "aider --model {model} --think={effort} {prompt}";
    assert_eq!(
        with_options(text, &choice("aider", "", "a/b", "high")).unwrap(),
        "aider --model a/b --think=high {prompt}"
    );
    for (old, new) in [
        (
            "opencode run --agent r --model a/b --variant high {prompt}",
            "opencode run --agent r --model 'a/b#high' {prompt}",
        ),
        ("opencode --model=a/b --variant high {prompt}", "opencode mini --model='a/b#high' {prompt}"),
        ("opencode --agent r --prompt {prompt}", "opencode mini --agent r --prompt {prompt}"),
        ("opencode run --agent r {prompt}", "opencode run --agent r {prompt}"),
        ("opencode --prompt {prompt}", "opencode --prompt {prompt}"),
    ] {
        assert_eq!(opencode_2(old).unwrap(), new);
    }
    assert!(opencode_2("opencode run --variant high {prompt}").is_err());
    let mini = "opencode mini --agent r --prompt {prompt}";
    assert_eq!(
        resume_command("opencode", mini, Kartaro, "ID").unwrap(),
        "opencode mini --session ID --agent r --prompt {prompt}"
    );
    let e = with_options(text, &choice("aider", "", "a/b", "")).unwrap_err();
    assert_eq!(e.to_string(), "the command of aider needs a value for {effort}");
}

#[test]
fn cursor_has_the_effort_in_the_model() {
    let with = |text: &str, model: &str| {
        let choice = AgentChoice { model: model.into(), effort: "high".into(), ..AgentChoice::of("cursor-agent") };
        cursor_effort(&with_options(text, &choice)?, || Ok(["gpt-5-high", "old-high"].map(String::from).to_vec()))
    };
    for (text, model, new) in [
        ("cursor-agent {prompt}", "gpt-5", "cursor-agent --model gpt-5-high {prompt}"),
        (
            "cursor-agent -p {prompt}",
            "m[fast=false,effort=low]",
            "cursor-agent --model 'm[fast=false,effort=high]' -p {prompt}",
        ),
        ("cursor-agent --model=old {prompt}", "", "cursor-agent --model=old-high {prompt}"),
        ("cursor-agent --model m[effort={effort}] {prompt}", "", "cursor-agent --model m[effort=high] {prompt}"),
    ] {
        assert_eq!(with(text, model).unwrap(), new);
    }
    let e = with("cursor-agent {prompt}", "auto").unwrap_err();
    assert_eq!(e.to_string(), "Cursor CLI has no model auto with the effort high");
    let e = with("cursor-agent {prompt}", "").unwrap_err();
    assert_eq!(e.to_string(), "Cursor CLI needs a model for the effort high");
}

#[test]
fn new_ids_are_uuids() {
    let (a, b) = (new_id().unwrap(), new_id().unwrap());
    assert_ne!(a, b);
    assert_eq!((a.len(), &a[14..15]), (36, "4"));
}

#[test]
fn the_folders_come_from_the_environment() {
    let s = Stores::with(|n| (n == "HOME").then(|| "/h".into()));
    assert_eq!(s.claude, Path::new("/h/.claude/projects"));
    assert_eq!(s.opencode, Path::new("/h/.local/share/opencode/opencode.db"));
    let s = Stores::with(|n| (n == "CODEX_HOME").then(|| "/c".into()));
    assert_eq!(s.codex, Path::new("/c/sessions"));
    let s = Stores::with(|n| (n == "XDG_CONFIG_HOME").then(|| "/x".into()));
    assert_eq!(s.cursor, Path::new("/x/cursor/chats"));
    let s = Stores::with(|n| (n == "GEMINI_CLI_HOME").then(|| "/g".into()));
    assert_eq!(s.gemini, Path::new("/g/.gemini/tmp"));
    let s = Stores::with(|n| (n == "COPILOT_HOME").then(|| "/p".into()));
    assert_eq!(s.copilot, Path::new("/p/session-state"));
    let s = Stores::with(|n| (n == "JUNIE_HOME").then(|| "/j".into()));
    assert_eq!(s.junie, Path::new("/j/sessions"));
    let s = Stores::with(|n| (n == "GROK_HOME").then(|| "/k".into()));
    assert_eq!(s.grok, Path::new("/k"));
}

#[test]
fn find_gives_an_id_only_when_it_is_sure() {
    let dir = std::env::temp_dir().join(format!("kartaro-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let stores = Stores::with(|n| (n == "HOME").then(|| dir.clone()));
    let write = |path: PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let now = crate::now();
    let repo = Path::new("/repo");
    // No files at all.
    for agent in ["opencode", "agy", "codex", "claude", "gemini", "commandcode", "junie"] {
        assert_eq!(stores.find(agent, repo, now, &[]), None);
    }

    std::fs::create_dir_all(stores.opencode.parent().unwrap()).unwrap();
    let db = Connection::open(&stores.opencode).unwrap();
    db.execute_batch("CREATE TABLE session (id TEXT, directory TEXT, parent_id TEXT, time_created INTEGER)").unwrap();
    let add = |id: &str, dir: &str, parent: Option<&str>, at: i64| {
        db.execute("INSERT INTO session VALUES (?1, ?2, ?3, ?4)", (id, dir, parent, at * 1000)).unwrap();
    };
    add("old", "/repo", None, now - 5);
    add("other", "/else", None, now + 1);
    add("child", "/repo", Some("a"), now + 1);
    add("late", "/repo", None, now + FIND_SECS + 5);
    add("a", "/repo", None, now + 1);
    assert_eq!(stores.find("opencode", repo, now, &[]).as_deref(), Some("a"));
    add("b", "/repo", None, now + 2);
    assert_eq!(stores.find("opencode", repo, now, &[]), None);
    assert_eq!(stores.find("opencode", repo, now, &["a".into()]).as_deref(), Some("b"));
    // OpenCode 2 has a new table, with a copy of the old conversations.
    db.execute_batch(
        "CREATE TABLE session_v2 AS SELECT * FROM session WHERE id = 'b'; DELETE FROM session WHERE id = 'a';
             CREATE TABLE session_message (session_id TEXT, time_updated INTEGER);
             CREATE TABLE part (session_id TEXT, time_updated INTEGER);
             INSERT INTO session_message VALUES ('b', 5000), ('b', 7000); INSERT INTO part VALUES ('old', 3000);",
    )
    .unwrap();
    assert_eq!(stores.find("opencode", repo, now, &[]).as_deref(), Some("b"));
    assert_eq!([stores.last_write("opencode", "b"), stores.last_write("opencode", "old")], [Some(7), Some(3)]);
    db.execute_batch("DROP TABLE session").unwrap();
    assert_eq!(stores.find("opencode", repo, now, &[]).as_deref(), Some("b"));

    write(stores.agy.join("conversations/x.db"), "");
    let summaries = Connection::open(stores.agy.join("conversation_summaries.db")).unwrap();
    summaries.execute_batch(
        r#"CREATE TABLE conversation_summaries (conversation_id TEXT, workspace_uris TEXT, parent_conversation_id TEXT);
               INSERT INTO conversation_summaries VALUES ('x', '["file:///repo"]', ''), ('y', '["file:///repo2"]', '');"#,
    )
    .unwrap();
    assert_eq!(stores.find("agy", repo, now, &[]).as_deref(), Some("x"));
    assert!(stores.last_write("agy", "x").is_some_and(|at| at >= now - 5));
    assert_eq!(stores.last_write("agy", "y"), None);
    assert_eq!(stores.find("agy", repo, now - FIND_SECS - 60, &[]), None);

    write(stores.codex.join("2026/01/02/rollout-1.jsonl"), "{\"payload\":{\"id\":\"c\",\"cwd\":\"/repo\"}}\n{}\n");
    write(stores.codex.join("2026/01/02/rollout-2.jsonl"), "not json\n");
    assert_eq!(stores.find("codex", repo, now, &[]).as_deref(), Some("c"));

    let chat = |id: &str, cwd: &str, at: i64| {
        let at = jiff::Timestamp::from_second(at).unwrap();
        let text = format!(r#"{{"type":"session","id":"{id}","timestamp":"{at}","cwd":"{cwd}"}}"#);
        write(stores.commandcode.join(format!("x/{id}.jsonl")), &text);
    };
    chat("cc-old", "/repo", now - 5);
    chat("cc-other", "/else", now + 1);
    chat("cc", "/repo", now + 1);
    write(stores.commandcode.join("x/cc.checkpoints.jsonl"), r#"{"type":"checkpoint","id":"no","cwd":"/repo"}"#);
    write(stores.commandcode.join("x/cc.meta.json"), "{}");
    assert_eq!(stores.find("commandcode", repo, now, &[]).as_deref(), Some("cc"));
    assert_eq!(stores.file("commandcode", "cc"), Some(stores.commandcode.join("x/cc.jsonl")));
    chat("cc-2", "/repo", now + 2);
    assert_eq!(stores.find("commandcode", repo, now, &[]), None);
    assert_eq!(stores.find("commandcode", repo, now, &["cc".into()]).as_deref(), Some("cc-2"));

    let row = |id: &str, dir: &str, at: i64| {
        format!("{{\"sessionId\":\"{id}\",\"projectDir\":\"{dir}\",\"createdAt\":{}}}\n", at * 1000)
    };
    let index = [row("old", "/repo", now - 5), row("other", "/else", now + 1), row("j", "/repo", now + 1)].concat();
    write(stores.junie.join("index.jsonl"), &index);
    assert_eq!(stores.find("junie", repo, now, &[]).as_deref(), Some("j"));
    write(stores.junie.join("index.jsonl"), &(index + &row("j2", "/repo", now + 2)));
    assert_eq!(stores.find("junie", repo, now, &[]), None);
    write(stores.junie.join("j/events.jsonl"), "");
    assert!(stores.last_write("junie", "j").is_some_and(|at| at >= now - 5));

    write(stores.copilot.join("p/events.jsonl"), "");
    assert!(stores.exists("copilot", "p") && !stores.exists("copilot", "k"));
    write(stores.grok.join("agent-host/sessions/g/session.sqlite"), "");
    write(stores.grok.join("sessions/%2Frepo/h/updates.jsonl"), "");
    assert!(stores.exists("grok", "g") && stores.exists("grok", "h") && !stores.exists("grok", "k"));
    write(stores.claude.join("-repo/k.jsonl"), "");
    write(stores.pi.join("--repo--/2026_p.jsonl"), "");
    write(stores.cursor.join("hash/c/store.db"), "");
    assert!(stores.exists("cursor-agent", "c") && !stores.exists("cursor-agent", "k"));
    assert!(stores.exists("claude", "k") && !stores.exists("claude", "p"));
    assert!(stores.exists("pi", "p") && !stores.exists("pi", "k"));
    drop((db, summaries));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_skip_option_stays_with_the_other_arguments() {
    use RunMode::{Headless, Kartaro};
    let skip = |agent, mode| with_skip(agent, &default_command(agent, mode)).unwrap();
    let resume = |agent, mode| resume_command(agent, &skip(agent, mode), mode, "ID").unwrap();
    assert_eq!(resume("claude", Headless), "claude --resume ID --dangerously-skip-permissions -p {prompt}");
    assert_eq!(resume("commandcode", Headless), "commandcode --resume ID --yolo -p {prompt}");
    let codex = "codex exec --dangerously-bypass-approvals-and-sandbox resume ID {prompt}";
    assert_eq!(resume("codex", Headless), codex);
    assert_eq!(resume("opencode", Headless), "opencode run --session ID --auto {prompt}");

    let choice = AgentChoice { model: "opus".into(), ..AgentChoice::of("claude") };
    let command = with_options(&skip("claude", Headless), &choice).unwrap();
    assert_eq!(command, "claude --model opus --dangerously-skip-permissions -p {prompt}");

    // The small terminal of OpenCode 2 does not have the option.
    assert_eq!(opencode_2_resume(&resume("opencode", Kartaro)), "opencode mini --session ID --prompt {prompt}");
    let mini = opencode_2("opencode --model a/b --auto --prompt {prompt}").unwrap();
    assert_eq!(mini, "opencode mini --model a/b --prompt {prompt}");
    assert_eq!(with_skip("opencode", &mini), None);
    assert_eq!(
        opencode_2("opencode run --model a/b --auto {prompt}").unwrap(),
        "opencode run --model a/b --auto {prompt}"
    );
}
