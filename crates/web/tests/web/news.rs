//! The activity of the agents, "While you were away" and the conversations that wait for the human.

use kartaro_core::config;

use super::*;

const HOUR: i64 = 3600;

fn pi() -> Actor {
    Actor::Agent("pi".into())
}

fn status(status: Status) -> TaskUpdate {
    TaskUpdate { status: Some(status), ..Default::default() }
}

/// Writes the last use of the board, as another process does.
fn seen(b: &Bench, at: i64) {
    std::fs::write(b.dir.join("away.json"), format!("{{\"seen\":{at},\"period\":null}}")).unwrap();
}

#[tokio::test]
async fn the_bell_shows_the_activity_and_marks_it_as_seen() {
    let mut b = Bench::login("news-activity").await;
    let empty = b.get("/layer/activity").await.text;
    assert!(empty.contains("No activity yet"), "{empty}");
    assert!(!b.get("/p/api").await.text.contains("class=\"bubble\""));

    b.card("Other");
    b.s.update_task(&pi(), "api#1", status(Status::Doing)).unwrap();
    b.s.update_task(&pi(), "api#2", status(Status::Review)).unwrap();
    for page in ["/p/api", "/?view=inbox"] {
        let text = b.get(page).await.text;
        let bubble = text.split("class=\"bubble\">").nth(1).and_then(|t| t.split('<').next());
        // The agent moved two cards and took one.
        assert_eq!(bubble, Some("3"), "{page}");
    }
    let panel = b.get("/layer/activity?project=api").await.text;
    assert!(panel.contains("pi moved api#1") && panel.contains("title=\"New\""), "{panel}");
    // The filter "Needs action" hides only the two items of the card that does not wait for the human.
    assert_eq!(panel.matches("data-quiet").count(), 2, "{panel}");
    // A read of the panel writes nothing. The script tells that the human saw it.
    assert!(b.get("/p/api").await.text.contains("class=\"bubble\""));
    let at = now().to_string();
    b.done("/do/activity-seen", &[("project", "api"), ("at", &at)]).await;
    assert!(!b.get("/p/api").await.text.contains("class=\"bubble\""));

    // A time in the future does not hide the next activity.
    let later = (now() + HOUR).to_string();
    b.done("/do/activity-seen", &[("project", ""), ("at", &later)]).await;
    let config = config::read(&b.dir).unwrap();
    assert!(config.gui.activity_seen("api").unwrap() <= now());
    b.refused("/do/activity-seen", &[("project", "none"), ("at", "1")]).await;
}

#[tokio::test]
async fn an_absence_shows_what_the_agents_did() {
    let mut b = Bench::login("news-away").await;
    for i in 2..=10 {
        b.card(&format!("Card {i} {SCRIPT}"));
        b.s.update_task(&pi(), &format!("api#{i}"), status(Status::Review)).unwrap();
    }
    seen(&b, now() - HOUR);
    // The digest ends before the time of the return, so the moves must be older than it.
    b.sql("UPDATE task_changes SET created_at = created_at - 60");
    assert_eq!(b.done("/do/used", &[]).await["away"], true);
    assert_eq!(b.done("/do/used", &[]).await["away"], serde_json::Value::Null, "the absence ended");
    let line = "While you were away: 9 to review";
    for page in ["/", "/p/api", "/p/api?view=inbox", "/?view=agents"] {
        assert!(b.get(page).await.text.contains(line), "{page}");
    }
    // "Waiting for me" of all the projects has the digest in place of the line.
    let page = b.get("/?view=inbox").await.text;
    assert!(!page.contains(line) && page.contains("Ready for review (9)") && page.contains("and 1 more"), "{page}");
    assert!(page.contains("href=\"/p/api/2?view=inbox") && !page.contains(SCRIPT), "{page}");
    assert!(!page.contains("All clear"));

    b.done("/do/away-dismiss", &[]).await;
    for page in ["/p/api", "/?view=inbox"] {
        assert!(!b.get(page).await.text.contains("While you were away"), "{page}");
    }
}

#[tokio::test]
async fn a_conversation_that_waits_is_in_waiting_for_me() {
    let b = Bench::login("news-bell").await;
    let talk = b.talk(false, "working");
    assert!(b.get("/p/api?view=inbox").await.text.contains("All clear"));
    b.ask(talk, "permission", &serde_json::json!({ "toolCall": {}, "options": [] }));
    let address = format!("/p/api?view=chats&amp;talk={talk}");
    for page in ["/p/api?view=inbox", "/?view=inbox"] {
        let text = b.get(page).await.text;
        assert!(!text.contains("All clear") && text.contains(&address), "{page}: {text}");
        assert!(text.contains("How does &lt;b&gt; work?"), "{text}");
        assert!(text.contains("title=\"Waiting for me\""), "the count of the project: {text}");
    }
}
