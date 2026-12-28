//! The dialog of a card, the questions, the review and the files.

use super::*;

/// The agent asks a question with two options on `card`. The value is the ID of the question.
fn ask(b: &mut Bench, card: &str) -> String {
    let option = |label: &str| QuestionOption { label: label.into(), description: format!("About {label} {SCRIPT}") };
    let question = Question {
        header: "Color".into(),
        question: format!("Which color? {SCRIPT}"),
        options: vec![option("Red"), option("Blue")],
        ..Default::default()
    };
    let more = Question { question: "Why?".into(), ..Default::default() };
    // Only the owner can ask.
    let agent = Actor::agent("claude").unwrap();
    b.s.update_task(&agent, card, TaskUpdate { status: Some(Status::Doing), ..Default::default() }).unwrap();
    b.s.ask_human("claude", card, &[question, more]).unwrap();
    let d = b.s.task_detail(card).unwrap();
    open_question(d.task.status, &d.comment_list).unwrap().id.to_string()
}

fn put(b: &mut Bench, card: &str, status: Status) {
    b.s.update_task(&Actor::Human, card, TaskUpdate { status: Some(status), ..Default::default() }).unwrap();
}

/// The card has a branch of the workflow.
fn branch(b: &Bench, card: i64) {
    b.sql(&format!(
        "INSERT INTO runs (task_id, rule, entry, agent, mode, prompt, state, created_at, started_at, branch) \
         VALUES ({card}, 'work', 1, 'claude', 'headless', 'x', 'done', 1, 1, 'kartaro/api-{card}')"
    ));
}

#[tokio::test]
async fn the_texts_change_and_undo_brings_them_back() {
    let mut b = Bench::login("card-texts").await;
    b.card("Two");
    let first = b.s.task("api#1").unwrap();
    // The browser sends only the changed fields.
    b.done("/do/card", &[("card", "api#1"), ("title", " New\nname "), ("tags", "a, b"), ("waits_on", "api#2")]).await;
    let t = b.s.task("api#1").unwrap();
    assert_eq!((t.title.as_str(), &t.description), ("New name", &first.description));
    assert_eq!((t.tags, t.waits_on), (vec!["a".to_string(), "b".into()], vec!["api#2".to_string()]));
    b.done("/do/undo", &[]).await;
    assert_eq!(b.s.task("api#1").unwrap().title, first.title);

    b.done("/do/card", &[("card", "api#2"), ("parent", " api#1 ")]).await;
    assert_eq!(b.s.task("api#2").unwrap().parent.as_deref(), Some("api#1"));
    b.done("/do/card", &[("card", "api#2"), ("parent", ""), ("description", "")]).await;
    assert_eq!(b.s.task("api#2").unwrap().parent, None);
    b.done("/do/card", &[("card", "api#2")]).await;

    assert_eq!(b.refused("/do/card", &[("card", "api#1"), ("title", "  ")]).await, "Enter a title.");
    b.refused("/do/card", &[("card", "api#1"), ("waits_on", "api#77")]).await;
    b.refused("/do/card", &[("card", "api#77"), ("title", "x")]).await;
}

/// An agent marks the steps at the same time, so a change is only for the step that the human saw.
#[tokio::test]
async fn a_step_changes_only_when_it_is_the_same_step() {
    let b = Bench::login("card-steps").await;
    let steps = |b: &Bench| -> Vec<(String, bool)> {
        b.s.task("api#1").unwrap().steps.into_iter().map(|s| (s.text, s.done)).collect()
    };
    let change = |action: &'static str, index: &'static str, text: &'static str| {
        [("card", "api#1"), ("action", action), ("index", index), ("text", text)]
    };
    b.done("/do/step", &change("done", "1", SCRIPT)).await;
    b.done("/do/step", &change("open", "0", "First")).await;
    assert_eq!(steps(&b), [("First".to_string(), false), (SCRIPT.to_string(), true)]);
    b.done("/do/step", &[("card", "api#1"), ("action", "add"), ("text", "Third")]).await;
    b.done("/do/step", &change("remove", "0", "First")).await;
    assert_eq!(steps(&b), [(SCRIPT.to_string(), true), ("Third".to_string(), false)]);
    for wrong in [change("remove", "0", "First"), change("done", "9", "Third"), change("x", "1", "Third")] {
        b.refused("/do/step", &wrong).await;
    }
    assert_eq!(steps(&b).len(), 2);
}

#[tokio::test]
async fn the_agent_and_the_reviewers_of_a_card() {
    let mut b = Bench::login("card-agent").await;
    let draft = MemberDraft { name: "Ana".into(), choice: AgentChoice::of("claude"), ..Default::default() };
    let ana = b.s.create_member(&Actor::Human, "api", draft).unwrap();
    // In the menu of the reviewers, a member has its negative ID.
    let (own, member) = ((-ana).to_string(), format!("member:{ana}"));
    b.done("/do/agent", &[("card", "api#1"), ("agent", &member)]).await;
    assert_eq!(b.s.task("api#1").unwrap().agent.unwrap().member, Some(ana));
    assert!(b.get("/p/api/1").await.text.contains("Ana"));
    b.done("/do/agent", &[("card", "api#1"), ("agent", "claude"), ("model", "opus"), ("effort", "high")]).await;
    let choice = b.s.task("api#1").unwrap().agent.unwrap();
    assert_eq!((choice.agent.as_str(), choice.model.as_str(), choice.member), ("claude", "opus", None));
    // Kartaro runs these values as a command.
    for wrong in [("agent", "/tmp/evil"), ("agent", "member:x"), ("agent", "member:99")] {
        b.refused("/do/agent", &[("card", "api#1"), wrong]).await;
    }
    for model in ["x; touch /tmp/x", "$(id)", "a b", "`id`", "--flag"] {
        b.refused("/do/agent", &[("card", "api#1"), ("agent", "claude"), ("model", model)]).await;
    }
    assert_eq!(b.s.task("api#1").unwrap().agent.unwrap().model, "opus");
    b.done("/do/agent", &[("card", "api#1"), ("agent", "")]).await;
    assert_eq!(b.s.task("api#1").unwrap().agent, None);

    b.done("/do/reviewers", &[("card", "api#1"), ("id", &own), ("on", "true")]).await;
    assert_eq!(b.s.task("api#1").unwrap().reviewers.unwrap().members, [ana]);
    b.done("/do/reviewers", &[("card", "api#1"), ("id", "0"), ("on", "false"), ("default", "true")]).await;
    assert_eq!(b.s.task("api#1").unwrap().reviewers, None);

    let layer = b.get(&format!("/layer/agent?card=api%231&agent=member%3A{ana}")).await.text;
    assert!(layer.contains("Agent of api#1") && layer.contains("By the workflow") && layer.contains("Ana"), "{layer}");
    let layer = b.get("/layer/agent?card=api%231&agent=claude").await.text;
    assert!(layer.contains("agent-model") && layer.contains("agent-effort"), "{layer}");
    // The read of a list starts the CLI.
    let list = b.get("/layer/agent-list?name=model&project=api&agent=%2Ftmp%2Fevil").await;
    assert_eq!(list.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn the_human_answers_the_question_that_the_page_shows() {
    let mut b = Bench::login("card-answer").await;
    let old = ask(&mut b, "api#1");
    for path in ["/p/api/1", "/?view=inbox", "/p/api?view=inbox"] {
        let page = b.get(path).await.text;
        assert!(page.contains("Which color?") && page.contains("Other answer…") && page.contains("Red"), "{path}");
        assert!(!page.contains(SCRIPT), "{path}: {page}");
    }
    let answer = |question: &str, option: &str| {
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        vec![pair("card", "api#1"), pair("question", question), pair("option-0", option), pair("other-1", "Because")]
    };
    let send = async |b: &Bench, values: &[(String, String)], ok: bool| {
        let values: Vec<(&str, &str)> = values.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let reply = b.act("/do/answer", &values).await;
        assert_eq!(reply.status.is_success(), ok, "{values:?}: {}", reply.text);
    };
    send(&b, &answer(&old, "2"), false).await;
    send(&b, &answer("999", "1"), false).await;
    send(&b, &answer(&old, "1"), true).await;
    let d = b.s.task_detail("api#1").unwrap();
    assert_ne!(d.task.status, Status::AwaitingHuman);
    let own = answer_of(&d.comment_list, old.parse().unwrap()).unwrap();
    assert_eq!(own.answers[0].selected, ["Blue"]);
    assert_eq!(own.answers[1].other.as_deref(), Some("Because"));
    // A second click, and an old page over a new question, change nothing.
    send(&b, &answer(&old, "0"), false).await;
    ask(&mut b, "api#1");
    send(&b, &answer(&old, "0"), false).await;
    let page = b.get("/p/api/1").await.text;
    assert!(page.contains("Save to memory") && page.contains("Sent the answer"), "{page}");
}

#[tokio::test]
async fn the_review_approves_or_sends_the_card_back() {
    let mut b = Bench::login("card-review").await;
    b.card("Two");
    put(&mut b, "api#1", Status::Review);
    put(&mut b, "api#2", Status::Review);
    let page = b.get("/p/api?view=review").await.text;
    assert!(page.contains("To review") && page.contains("No code") && page.contains("/do/approve"), "{page}");
    assert!(!page.contains(SCRIPT), "{page}");

    // The agent needs a reason.
    let error = b.refused("/do/comment", &[("card", "api#1"), ("comment", "  "), ("action", "changes")]).await;
    assert!(error.contains("Enter a comment or add a line note"), "{error}");
    b.done("/do/comment", &[("card", "api#1"), ("comment", "Add a test"), ("action", "changes")]).await;
    let d = b.s.task_detail("api#1").unwrap();
    assert_eq!((d.task.status, d.comment_list[0].body.as_str()), (Status::Todo, "Add a test"));
    // The page can be older than the card.
    b.refused("/do/comment", &[("card", "api#1"), ("comment", "x"), ("action", "changes")]).await;
    b.refused("/do/approve", &[("card", "api#1")]).await;

    // Kartaro does not merge from the browser, so the human must know it.
    branch(&b, 2);
    let reply = b.done("/do/approve", &[("card", "api#2")]).await;
    assert_eq!(b.s.task("api#2").unwrap().status, Status::Review);
    let layer = b.get(reply["layer"].as_str().unwrap()).await.text;
    assert!(layer.contains("kartaro/api-2") && layer.contains("Approve without merge"), "{layer}");
    let reply = b.done("/do/approve", &[("card", "api#2"), ("no_merge", "true")]).await;
    assert_eq!((b.s.task("api#2").unwrap().status, reply["close"].as_str()), (Status::Done, Some("api#2")));
    assert!(b.get("/?view=review").await.text.contains("Nothing to review"));
    assert!(b.get("/?view=inbox").await.text.contains("All clear"));
}

#[tokio::test]
async fn a_comment_changes_and_goes_away() {
    let b = Bench::login("card-comment").await;
    let comments = |b: &Bench| -> Vec<(i64, String)> {
        b.s.task_detail("api#1").unwrap().comment_list.into_iter().map(|c| (c.id, c.body)).collect()
    };
    b.done("/do/comment", &[("card", "api#1"), ("comment", "See api#1 and [x](javascript:alert)")]).await;
    let page = b.get("/p/api/1").await.text;
    assert!(page.contains("href=\"/p/api/1\"") && !page.contains("href=\"javascript"), "{page}");
    let id = comments(&b)[0].0.to_string();
    let layer = b.get(&format!("/layer/comment?card=api%231&id={id}")).await.text;
    assert!(layer.contains("See api#1"), "{layer}");
    b.done("/do/comment-edit", &[("card", "api#1"), ("id", &id), ("text", "New")]).await;
    assert_eq!(comments(&b)[0].1, "New");
    assert!(b.get(&format!("/layer/comment-delete?card=api%231&id={id}")).await.text.contains("Delete the comment?"));
    b.done("/do/comment-delete", &[("card", "api#1"), ("id", &id)]).await;
    assert!(comments(&b).is_empty());
    b.refused("/do/comment", &[("card", "api#1"), ("comment", " ")]).await;
    b.refused("/do/comment-edit", &[("card", "api#1"), ("id", &id), ("text", "x")]).await;
    assert_eq!(b.get("/layer/comment?card=api%231&id=99").await.status, StatusCode::NOT_FOUND);
}

/// The dialog marks the card as seen with a write, because a read of a page must not write.
#[tokio::test]
async fn the_dialog_marks_the_card_as_seen() {
    let mut b = Bench::login("card-seen").await;
    let agent = Actor::agent("claude").unwrap();
    b.s.update_task(&agent, "api#1", TaskUpdate { comment: Some("Done".into()), ..Default::default() }).unwrap();
    assert!(b.get("/p/api/1").await.text.contains("data-unread"));
    b.done("/do/seen", &[("card", "api#1")]).await;
    assert!(!b.get("/p/api/1").await.text.contains("data-unread"));
    let project = b.s.project("api").unwrap().id;
    assert!(b.s.unread(project).unwrap().is_empty());
}

#[tokio::test]
async fn a_file_shows_only_when_it_is_a_usual_image() {
    let mut b = Bench::login("card-files").await;
    let attach = async |b: &Bench, name: &str, mime: &str, bytes: Vec<u8>| {
        let request = Request::post(format!("/do/attach?card=api%231&name={name}"))
            .header("cookie", &b.cookie)
            .header("content-type", mime)
            .header("host", "localhost:4780")
            .header("origin", "http://localhost:4780");
        b.send(request.body(Body::from(bytes)).unwrap()).await
    };
    let png = b"\x89PNG\r\n\x1a\n".to_vec();
    let reply = attach(&b, "shot.png", "image/png", png).await;
    assert!(reply.status.is_success() && reply.text.contains("![shot.png]("), "{}", reply.text);
    attach(&b, "evil.svg", "image/svg+xml", format!("<svg>{SCRIPT}</svg>").into_bytes()).await;
    attach(&b, "evil.html", "text/html", SCRIPT.into()).await;
    let files = b.s.task_detail("api#1").unwrap().attachments;
    assert_eq!(files.len(), 3);
    for (file, kind, place) in [
        (&files[0], "image/png", "inline"),
        (&files[1], "application/octet-stream", "attachment"),
        (&files[2], "application/octet-stream", "attachment"),
    ] {
        let reply = b.get(&format!("/files/{}", file.id)).await;
        assert_eq!((reply.status, reply.header("content-type")), (StatusCode::OK, kind), "{}", file.name);
        assert!(reply.header("content-disposition").starts_with(place), "{}", file.name);
        assert_eq!(reply.header("x-content-type-options"), "nosniff");
    }
    // Two bytes over the limit get the error of the core, and a very large body gets the one of the server.
    let large = attach(&b, "large.bin", "application/octet-stream", vec![0; MAX_ATTACHMENT_BYTES + 2]).await;
    assert_eq!(large.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", large.text);
    let huge = attach(&b, "huge.bin", "application/octet-stream", vec![0; MAX_ATTACHMENT_BYTES + 1024 * 1024]).await;
    assert_eq!(huge.status, StatusCode::PAYLOAD_TOO_LARGE);

    let page = b.get("/p/api/1").await.text;
    assert!(page.contains("Attachments") && page.contains(&format!("src=\"/files/{}\"", files[0].id)), "{page}");
    let layer = b.get(&format!("/layer/file-delete?card=api%231&name=shot.png&id={}", files[0].id)).await.text;
    assert!(layer.contains("Delete “shot.png”?"), "{layer}");
    b.done("/do/file-delete", &[("card", "api#1"), ("id", &files[0].id.to_string())]).await;
    assert_eq!(b.get(&format!("/files/{}", files[0].id)).await.status, StatusCode::NOT_FOUND);
    b.cookie.clear();
    assert_eq!(b.get(&format!("/files/{}", files[1].id)).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_human_decides_about_the_notes_of_the_agents() {
    let mut b = Bench::login("card-notes").await;
    let agent = Actor::agent("claude").unwrap();
    for text in ["Use make", SCRIPT] {
        b.s.add_note(&agent, "api", text).unwrap();
    }
    let page = b.get("/p/api?view=inbox").await.text;
    assert!(page.contains("claude suggests a note for the memory of api") && !page.contains(SCRIPT), "{page}");
    let notes = b.s.pending_notes().unwrap();
    let id = notes[0].id.to_string();
    assert!(b.get(&format!("/layer/note?id={id}")).await.text.contains("Edit and accept the note"));
    b.done("/do/note-accept", &[("id", &id), ("text", "Use make check")]).await;
    b.done("/do/note-delete", &[("id", &notes[1].id.to_string())]).await;
    assert!(b.s.pending_notes().unwrap().is_empty());
    assert_eq!(b.get(&format!("/layer/note?id={id}")).await.status, StatusCode::NOT_FOUND);
    let reply = b.done("/do/note", &[("project", "api"), ("text", "Color: Blue")]).await;
    assert_eq!(reply["toast"], "Saved to the memory of api");
    let memory: Vec<String> = b.s.memory("api").unwrap().into_iter().map(|n| n.body).collect();
    assert_eq!(memory, ["Use make check", "Color: Blue"]);
}

/// The preview of a text that is not saved is a read, but its address has no text of a card.
#[tokio::test]
async fn the_preview_shows_the_markdown() {
    let b = Bench::login("card-preview").await;
    let text = format!("**Bold** {SCRIPT}");
    let reply = b.act("/layer/preview", &[("card", "api#1"), ("text", &text)]).await;
    assert!(reply.text.contains("<strong>Bold</strong>") && !reply.text.contains(SCRIPT), "{}", reply.text);
    let evil = b.act_from(Some("http://localhost:5000"), "/layer/preview", &[("card", "api#1")]).await;
    assert_eq!(evil.status, StatusCode::FORBIDDEN);
}
