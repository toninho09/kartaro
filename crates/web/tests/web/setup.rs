//! "Getting started" and a new project: the folders of the server, the first commit, the link.

use std::process::Command;

use super::*;

/// A browser of a board with no project.
async fn empty(name: &str) -> Bench {
    let mut b = Bench::login(name).await;
    b.s.delete_project(&Actor::Human, "api", true).unwrap();
    b
}

fn folder(b: &Bench, path: &str) -> String {
    let dir = b.dir.join("home").join(path);
    std::fs::create_dir_all(&dir).unwrap();
    dir.to_string_lossy().into_owned()
}

/// The address of a page for a folder. A path of Windows has characters that an address cannot have.
fn at(page: &str, folder: &str, more: &[(&str, &str)]) -> String {
    let values = [&[("folder", folder)], more].concat();
    format!("{page}?{}", serde_urlencoded::to_string(values).unwrap())
}

fn git(dir: &str, args: &[&str]) {
    let who = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
    assert!(Command::new("git").arg("-C").arg(dir).args(who).args(args).output().unwrap().status.success());
}

#[tokio::test]
async fn the_guide_goes_from_an_agent_to_the_first_plan() {
    let mut b = empty("guide").await;
    let page = b.get("/").await.text;
    assert!(page.contains("Getting started") && page.contains("0/3"), "{page}");
    assert!(page.contains("Claude Code") && page.contains("Skip the guide") && !page.contains("cli-codex"), "{page}");
    // Only a CLI that is on the computer connects.
    assert!(b.refused("/do/connect", &[("agent", "codex")]).await.contains("not on the PATH"));
    assert!(b.refused("/do/connect", &[("agent", "sh")]).await.contains("not on the PATH"));
    let done = b.done("/do/connect", &[("agent", "claude")]).await;
    assert_eq!(done["toast"], "Connected Claude Code");
    assert_eq!(std::fs::read_to_string(b.dir.join("connected")).unwrap(), "claude");
    assert!(b.get("/").await.text.contains("1/3"));

    // The project comes back to the guide, also after a reload.
    let dir = folder(&b, "shop");
    let created = b.done("/do/project-new", &[("name", "Shop"), ("folder", &dir), ("autonomy", "Off")]).await;
    assert_eq!((created["toast"].as_str(), created["open"].as_str()), (Some("Created Shop"), Some("/?view=guide")));
    let page = b.get("/?view=guide").await.text;
    assert!(page.contains("2/3") && page.contains("/layer/plan?project=shop"), "{page}");
    let plan = b.s.start_plan(&Actor::Human, "shop", "Sell", AgentChoice::of("claude")).unwrap().id;
    assert!(b.get("/?view=guide").await.text.contains(&format!("plan={plan}")));

    let closed = b.done("/do/guide", &[("on", "false"), ("project", "shop")]).await;
    assert_eq!(closed["open"], "/p/shop");
    assert!(!b.get("/p/shop").await.text.contains("Getting started"));
    let open = b.done("/do/guide", &[("on", "true"), ("project", "shop")]).await;
    assert_eq!(open["open"], "/p/shop?view=guide");
    assert!(b.get("/p/shop").await.text.contains("Getting started"));
}

#[tokio::test]
async fn the_guide_ends_when_a_plan_has_cards() {
    let mut b = Bench::login("guide-end").await;
    let guide = "/p/api?view=guide";
    // The project of the bench has no folder.
    let page = b.get(guide).await.text;
    assert!(
        page.contains("The API has no repository folder.") && page.contains("/layer/folders?project=api"),
        "{page}"
    );
    let dir = folder(&b, "api");
    b.s.link_repo("api", &format!("path:{dir}"), Some(std::path::Path::new(&dir))).unwrap();
    assert!(b.get(guide).await.text.contains("The API is linked to its folder."));

    let id = b.s.start_plan(&Actor::Human, "api", "Sell", AgentChoice::of("claude")).unwrap().id;
    b.s.fail_plan(id, "the agent ended").unwrap();
    let page = b.get(guide).await.text;
    assert!(page.contains("The agent stopped before it sent a plan.") && page.contains("tab=agent"), "{page}");
    b.s.retry_plan(&Actor::Human, id).unwrap();
    let items = [kartaro_core::plan::PlanItem { title: "Shop".into(), ..Default::default() }];
    b.s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    let page = b.get(guide).await.text;
    assert!(page.contains("Review the draft") && !page.contains("tab=agent"), "{page}");
    b.s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    let page = b.get(guide).await.text;
    assert!(page.contains("The cards of the plan are on the board.") && page.contains("Skip the guide"), "{page}");

    // The last step is the connection of the agent.
    b.done("/do/connect", &[("agent", "claude")]).await;
    let page = b.get(guide).await.text;
    assert!(page.contains("Finish") && page.contains("Waiting for me") && !page.contains("Skip the guide"), "{page}");
}

#[tokio::test]
async fn the_default_agent_is_a_known_one() {
    let b = Bench::login("default-agent").await;
    assert!(b.refused("/do/default-agent", &[("agent", "rm -rf")]).await.contains("unknown agent"));
    b.done("/do/default-agent", &[("agent", "codex")]).await;
    assert!(std::fs::read_to_string(b.dir.join("config.toml")).unwrap().contains("default_agent = \"codex\""));
}

#[tokio::test]
async fn the_folders_stay_in_the_home_folder() {
    let b = Bench::login("folders").await;
    let home = b.dir.join("home").to_string_lossy().into_owned();
    folder(&b, "work/R&D");
    folder(&b, ".ssh");
    let list = b.get("/layer/folders").await.text;
    assert!(list.contains("work") && !list.contains(".ssh") && list.contains("disabled"), "{list}");
    let inside = b.get(&at("/layer/folders", &folder(&b, "work"), &[])).await.text;
    assert!(inside.contains("~/work") && inside.contains("R&amp;D") && !inside.contains("R&D"), "{inside}");
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc", b.dir.join("home/out")).unwrap();
    assert!(!b.get("/layer/folders").await.text.contains("home/out"));
    // A folder that does not exist gets the same reply as a folder that is not for the browser.
    let mut replies = Vec::new();
    for path in ["/etc", "/no-such-folder", &format!("{home}/.ssh"), &format!("{home}/.."), &format!("{home}/out")] {
        let reply = b.get(&at("/layer/folders", path, &[])).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{path}");
        replies.push(reply.text);
        let fields = [("name", "X"), ("folder", path), ("autonomy", "Off")];
        assert!(b.refused("/do/project-new", &fields).await.contains("not hidden"), "{path}");
        assert!(b.refused("/do/project-link", &[("project", "api"), ("folder", path)]).await.contains("not hidden"));
        assert!(b.refused("/do/first-commit", &[("folder", path), ("files", "")]).await.contains("not hidden"));
    }
    assert!(replies.windows(2).all(|two| two[0] == two[1]));
    assert_eq!(b.s.list_projects().unwrap().len(), 1);
}

#[tokio::test]
async fn a_new_project_links_its_folder_and_makes_the_first_commit() {
    let b = Bench::login("new-project").await;
    let dir = folder(&b, "Public API");
    std::fs::write(format!("{dir}/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(format!("{dir}/.env"), "KEY=1\n").unwrap();
    let address = |page: &str| at(page, &dir, &[("autonomy", "Automatic")]);
    let form = b.get(&address("/layer/project-new")).await.text;
    assert!(form.contains("value=\"Public API\"") && form.contains("Initialize repository"), "{form}");
    assert!(form.contains("no look of a human"), "{form}");

    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.name", "Test"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    let files =
        |page: &str| page.split("name=\"files\" value=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let page = b.get(&address("/layer/first-commit")).await.text;
    assert!(page.contains("main.rs") && page.contains(".env") && page.contains("Check these (1)"), "{page}");
    // The commit has only the files that the human read.
    std::fs::write(format!("{dir}/.gitignore"), ".env\n").unwrap();
    let old = b.done("/do/first-commit", &[("folder", &dir), ("files", &files(&page))]).await;
    assert!(old["error"].as_str().unwrap().contains("The files changed"), "{old}");
    let page = b.get(&address("/layer/first-commit")).await.text;
    let done = b.done("/do/first-commit", &[("folder", &dir), ("name", "Shop"), ("files", &files(&page))]).await;
    assert_eq!(done["toast"], "Created the first commit");
    assert!(done["layer"].as_str().unwrap().contains("name=Shop"));
    assert!(!b.get(&address("/layer/project-new")).await.text.contains("Initialize repository"));

    assert!(b.refused("/do/project-new", &[("name", " "), ("autonomy", "Off")]).await.contains("Enter a name"));
    assert!(b.refused("/do/project-new", &[("name", "Shop")]).await.contains("Select how"));
    let fields = [("name", "Shop"), ("folder", dir.as_str()), ("autonomy", "Assisted")];
    assert_eq!(b.done("/do/project-new", &fields).await["open"], "/p/shop");
    assert_eq!(b.s.repo_path("shop").unwrap().unwrap(), platform::real_path(Path::new(&dir)).unwrap());

    // A project with no folder gets one later.
    let linked = b.done("/do/project-link", &[("project", "api"), ("folder", &folder(&b, "docs"))]).await;
    assert_eq!(linked["toast"], "Linked ~/docs");
    assert!(b.s.repo_path("api").unwrap().is_some());
}
