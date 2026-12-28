//! The board, and the menus and dialogs over it.

use super::*;

#[tokio::test]
async fn a_card_shows_its_marks() {
    let mut b = Bench::login("board-marks").await;
    b.card("Two");
    let agent = Actor::Agent("claude-code".into());
    b.s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Doing), ..Default::default() }).unwrap();
    let new = NewTask { title: "Sub".into(), parent: Some("api#1".into()), ..Default::default() };
    b.s.create_task(&Actor::Human, "api", new).unwrap();
    let up = TaskUpdate { waits_on: Some(vec!["api#1".into()]), human: Some(true), ..Default::default() };
    b.s.update_task(&Actor::Human, "api#2", up).unwrap();
    b.s.add_log(&agent, "api#1", "Reading the code").unwrap();
    // The agent of `api#1` is quiet, and its run works.
    b.sql(
        "UPDATE tasks SET owner = 'claude-code', lease_at = 1 WHERE number = 1; \
         INSERT INTO runs (task_id, rule, entry, agent, mode, prompt, state, created_at, started_at) \
         SELECT id, 'work', 0, 'claude', 'headless', '', 'running', 1, 1 FROM tasks WHERE number = 1; \
         INSERT INTO requests (project_id, task_id, host, path, number, url, branch, remote, remote_branch, target, \
         pushed, squash, state, ci, created_at) SELECT project_id, id, 'gitlab.example', 'a/b', 12, \
         'https://gitlab.example/a/b/-/merge_requests/12', 'f', 'origin', 'f', 'main', 'abc', 0, 'open', 'failed', 1 \
         FROM tasks WHERE number = 1; \
         INSERT INTO merge_queue (task_id, target, kind, message, delete_branch, branch_commit, entry, reason, \
         created_at) SELECT id, 'main', 'squash', 'x', 0, 'abc', 0, 'a conflict', 1 FROM tasks WHERE number = 2;",
    );
    let board = b.get("/p/api").await.text;
    for text in [
        "No signal from claude-code",
        "Workflow: work by claude: running",
        "MR !12: ",
        "Subtasks: 0 of 1 finished",
        "Subtask of api#1",
        "Waits on api#1",
        "Changed by an agent",
        "<progress class=\"steps\" max=\"2\" value=\"1\"",
        "Working for",
        ">CC<",
        ">human<",
        "Priority P1",
    ] {
        assert!(board.contains(text), "{text}: {board}");
    }
    assert!(!board.contains(SCRIPT));
}

#[tokio::test]
async fn the_lanes_keep_the_cards_of_the_column() {
    let mut b = Bench::login("board-lanes").await;
    for (title, tags) in [("Two", "ux,bug"), ("Three", "bug")] {
        let tags = tags.split(',').map(String::from).collect();
        let card = NewTask { title: title.into(), tags, ..Default::default() };
        b.s.create_task(&Actor::Human, "api", card).unwrap();
    }
    let ids = |text: &str| {
        let ids: Vec<_> = text.split("id=\"card-").skip(1).map(|t| t.split('"').next().unwrap().to_string()).collect();
        (ids.len(), ids.into_iter().collect::<std::collections::HashSet<_>>().len())
    };
    // `api#2` is in two lanes, and each place has its own ID.
    assert_eq!(ids(&b.get("/p/api?group=tag").await.text), (4, 4));
    let lanes = b.get("/p/api?group=priority").await.text;
    assert!(ids(&lanes) == (3, 3) && lanes.contains(">P1<") && lanes.contains("No priority"), "{lanes}");
    assert!(lanes.contains("Group: Priority"));
    assert!(!b.get("/p/api").await.text.contains("class=\"lane\""));
}

#[tokio::test]
async fn a_long_column_shows_its_cards_in_parts() {
    let mut b = Bench::login("board-long").await;
    for i in 0..60 {
        b.card(&format!("Card {i}"));
    }
    let count = |text: &str| text.matches("data-card=\"api#").count();
    let first = b.get("/p/api").await.text;
    // A drop at the end of the part goes before the next card and not to the end of the column.
    assert!(
        count(&first) == 50 && first.contains("Show more (11)") && first.contains("data-next=\"api#51\""),
        "{first}"
    );
    let more = b.get("/p/api?cards=100").await.text;
    assert!(count(&more) == 61 && !more.contains("Show more"));
    let lanes = b.get("/p/api?group=priority").await.text;
    assert!(count(&lanes) == 50 && lanes.contains("Show more (11)"), "{lanes}");
}

#[tokio::test]
async fn my_tasks_and_the_filters_of_the_header() {
    let mut b = Bench::login("board-header").await;
    let draft = MemberDraft {
        name: "Ana".into(),
        choice: AgentChoice { agent: "claude".into(), ..Default::default() },
        ..Default::default()
    };
    b.s.create_member(&Actor::Human, "api", draft).unwrap();
    b.s.update_task(&Actor::Human, "api#1", TaskUpdate { human: Some(true), ..Default::default() }).unwrap();
    for path in ["/?view=my-tasks", "/p/api?view=my-tasks"] {
        let page = b.get(path).await.text;
        assert!(page.contains("<h1>My tasks</h1>") && page.contains("api#1") && !page.contains("New card"), "{path}");
    }
    let page = b.get("/p/api?q=tag:x+member:Ana").await.text;
    assert!(page.contains("0 of 1 cards") && page.contains("Remove this term"), "{page}");
    // The chip of a term has the address without the term.
    assert!(page.contains("href=\"/p/api?q=member%3AAna\"") && page.contains("href=\"/p/api?q=tag%3Ax\""), "{page}");
    assert!(page.contains("All members") && page.contains("Ana"), "{page}");
}

#[tokio::test]
async fn the_layers_open_with_the_text_of_the_cards_escaped() {
    let mut b = Bench::login("board-layers").await;
    b.card("Two");
    let new = NewTask { title: "Sub".into(), parent: Some("api#1".into()), ..Default::default() };
    b.s.create_task(&Actor::Human, "api", new).unwrap();
    let name = "%3Cscript%3Ealert(1)%3C%2Fscript%3E";
    for (path, text) in [
        ("/layer/new?project=api&status=todo".to_string(), "New card in The API"),
        ("/layer/new?project=api&status=todo&parent=api%231".into(), "New subtask of api#1"),
        ("/layer/card?card=api%231".into(), "Copy as Markdown"),
        ("/layer/markdown?card=api%231".into(), "# Login &lt;script&gt;"),
        ("/layer/delete?cards=api%231".into(), "Delete api#1 and its subtask?"),
        ("/layer/delete?cards=api%232".into(), "Delete api#2?"),
        ("/layer/delete?cards=api%231,api%232".into(), "Delete 2 cards?"),
        ("/layer/tag?cards=api%231,api%232".into(), "Tag 2 selected"),
        (format!("/layer/view?query={name}"), "Save filter"),
        (format!("/layer/view?name={name}"), "Change filter"),
        (format!("/layer/view-menu?name={name}"), "Move up"),
        (format!("/layer/view-delete?name={name}"), "Delete the filter"),
        ("/layer/help".into(), "Keyboard shortcuts"),
        ("/layer/palette?project=api&card=api%231".into(), "Pause agents in The API"),
        ("/layer/palette".into(), "Go to project The API (api)"),
        (format!("/layer/palette?text={name}"), "&lt;script&gt;"),
        ("/layer/palette-list?project=api&card=api%231&text=move+to".into(), "Move to Review"),
        ("/layer/palette-list?project=api&text=login".into(), "href=\"/p/api/1\""),
        ("/layer/palette-list?text=zzzz".into(), "No command or card"),
        ("/layer/suggestions?project=api&text=tag:&after=".into(), "data-before=\"tag:t&lt;b&gt; \""),
        ("/layer/suggestions?project=api&text=status:do&after=+tag:x".into(), "data-after=\"tag:x\""),
    ] {
        let reply = b.get(&path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert!(reply.text.contains(text) && !reply.text.contains(SCRIPT), "{path}: {}", reply.text);
    }
    assert_eq!(b.get("/layer/suggestions?project=api&text=hello").await.text, "");
    assert_eq!(b.get("/layer/card?card=api%2399").await.status, StatusCode::NOT_FOUND);
    // The commands of the parts that the web interface does not have do not show.
    let all = b.get("/layer/palette?project=api&card=api%231").await.text;
    assert!(!all.contains("Settings") && !all.contains("window") && !all.contains("in terminal"), "{all}");
}
