// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use kartaro_app::worker::NEEDS_APP;
use kartaro_core::config::RunMode;
use kartaro_core::{Actor, NewTask, Rule, Workflow};

use super::*;

const LIMIT: Duration = Duration::from_secs(20);

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kartaro-live-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn the_server_runs_the_workflows_and_tells_an_error_one_time() {
    let dir = temp("workflow");
    let (db, config) = (dir.join("kartaro.db"), dir.join("config.toml"));
    let mut s = Service::open(&db).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    // This agent needs a terminal, so the test starts no program.
    let work = Rule { enabled: true, mode: Some(RunMode::Kartaro), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    let mut add =
        || s.create_task(&Actor::Human, "api", NewTask { title: "Card".into(), ..Default::default() }).unwrap();
    let card = add().id;

    std::fs::write(&config, "not = [toml").unwrap();
    let live = Live::new(&db, &dir).unwrap();
    let (mut news, mut changes) = (live.news(), live.changes());
    let agents = live.start_agents(&db, "/nowhere/kartaro".into()).unwrap();
    let News::Notice(notice) = tokio::time::timeout(LIMIT, news.recv()).await.unwrap().unwrap() else {
        panic!("no error")
    };
    assert!(notice.error && notice.title == "Workflow" && notice.text().contains("\"error\":true"), "{notice:?}");

    // The next change reads the file again.
    std::fs::write(&config, "").unwrap();
    add();
    // A change of the config also changes the number, so the test waits for the card.
    let waits = |_: &(i64, u64)| live.flow().waiting.get(&card).is_some_and(|why| why == NEEDS_APP);
    tokio::time::timeout(LIMIT, changes.wait_for(waits)).await.unwrap().unwrap();
    tokio::time::timeout(LIMIT, live.end(agents)).await.unwrap();
    while let Ok(more) = news.try_recv() {
        assert!(!matches!(&more, News::Notice(n) if n.error), "{more:?}");
    }
    drop(live);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_oldest_conversation_leaves_the_memory() {
    let dir = temp("logs");
    let live = Live::new(&dir.join("kartaro.db"), &dir).unwrap();
    let key = |id: i64| lock(&live.talk(id)).key;
    let (first, second) = (key(1), key(2));
    assert_eq!((key(1), key(2)), (first, second));
    // The conversation 1 is the last one in use, so the conversation 2 goes away.
    assert_eq!(key(1), first);
    for id in 3..=LOGS as i64 + 1 {
        key(id);
    }
    assert_eq!(key(1), first);
    assert_ne!(key(2), second);
    drop(live);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_late_answer_changes_the_pages_one_time() {
    let dir = temp("late");
    let live = Live::new(&dir.join("kartaro.db"), &dir).unwrap();
    let number = || live.changes().borrow().1;
    live.set_late([7].into());
    live.set_late([7].into());
    assert_eq!((live.is_late(7), live.is_late(8), number()), (true, false, 1));
    live.set_late(HashSet::new());
    assert_eq!((live.is_late(7), number()), (false, 2));
    drop(live);
    let _ = std::fs::remove_dir_all(&dir);
}
