//! The plans: the list, the chart, the page of a draft and its approval.

use kartaro_core::plan::PlanItem;

use super::*;
use crate::agents::with_agent;

fn item(title: &str, waits_on: &[usize]) -> PlanItem {
    PlanItem { title: title.into(), waits_on: waits_on.to_vec(), ..Default::default() }
}

/// A plan of the project "api" with a draft of the agent.
fn draft(b: &mut Bench, goal: &str, items: &[PlanItem]) -> i64 {
    let id = b.s.start_plan(&Actor::Human, "api", goal, AgentChoice::of("fake")).unwrap().id;
    b.s.propose_plan(&Actor::Agent("fake".into()), id, Some("Use <b>Postgres</b>"), items).unwrap();
    id
}

/// The value of the hidden shape of the draft that the page shows.
fn shape(page: &str) -> String {
    let start = page.find("&quot;shape&quot;:&quot;").unwrap() + "&quot;shape&quot;:&quot;".len();
    page[start..].split("&quot;").next().unwrap().to_string()
}

struct Editor {
    b: Bench,
    id: String,
}

impl Editor {
    async fn new(name: &str) -> Self {
        let mut b = Bench::login(name).await;
        let items = [item(&format!("Schema {SCRIPT}"), &[]), item("Backfill", &[1]), item("Docs", &[])];
        let id = draft(&mut b, &format!("Move to Postgres {SCRIPT}"), &items).to_string();
        Self { b, id }
    }

    async fn page(&self, more: &str) -> String {
        let reply = self.b.get(&format!("/p/api?view=plans&plan={}{more}", self.id)).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
        reply.text
    }

    async fn set(&self, item: usize, field: &str, text: &str, on: bool) -> serde_json::Value {
        let shape = shape(&self.page("").await);
        let (item, on) = (item.to_string(), on.to_string());
        let values = [
            ("plan", self.id.as_str()),
            ("shape", &shape),
            ("item", &item),
            ("field", field),
            ("text", text),
            ("on", &on),
        ];
        self.b.done("/do/draft", &values).await
    }

    fn items(&self) -> Vec<DraftItem> {
        self.b.s.plan(self.id.parse().unwrap()).unwrap().draft().items
    }
}

#[tokio::test]
async fn the_list_and_the_chart_show_the_plans() {
    let mut b = Bench::login("plans").await;
    let empty = b.get("/p/api?view=plans").await.text;
    assert!(empty.contains("No plans yet") && empty.contains("/layer/plan?project=api"), "{empty}");
    let first = draft(&mut b, &format!("First {SCRIPT}"), &[item("One", &[]), item("Two", &[1])]);
    draft(&mut b, "Second", &[item("Three", &[])]);
    let page = b.get("/p/api?view=plans").await.text;
    assert!(page.contains("Drafts") && page.contains("2 cards to approve") && !page.contains(SCRIPT), "{page}");
    let found = b.get("/p/api?view=plans&q=second").await.text;
    assert!(found.contains(">Second</a>") && !found.contains("First &lt;script"), "{found}");
    assert!(b.get("/p/api?view=plans&q=zzz").await.text.contains("No plans match"));

    // "Waiting for me" has the drafts, and the sidebar counts them.
    let inbox = b.get("/p/api?view=inbox").await.text;
    assert!(inbox.contains("A draft of 2 cards waits for you.") && !inbox.contains(SCRIPT), "{inbox}");

    let items = b.s.plan(first).unwrap().draft().selected();
    let tasks = b.s.approve_plan(&Actor::Human, first, "", &items, Status::Todo, false).unwrap();
    let doing = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    b.s.update_task(&Actor::Human, &tasks[0].reference, doing).unwrap();
    let page = b.get("/p/api?view=plans").await.text;
    assert!(page.contains("In progress") && page.contains("0 of 2 done · 1 in progress"), "{page}");
    let chart = b.get("/p/api?view=plans&tab=timeline").await.text;
    assert!(
        chart.contains("class=\"bar\"") && chart.contains("Show the cards") && !chart.contains("style="),
        "{chart}"
    );
    let open = b.get(&format!("/p/api?view=plans&tab=timeline&open={first}&scale=hour")).await.text;
    assert!(open.contains("Hide the cards") && open.contains("data-end") && open.contains(" One</span>"), "{open}");

    // The page of the plan has the stages, or its chart. A card has its plan and its phases.
    let page = b.get(&format!("/p/api?view=plans&plan={first}")).await.text;
    assert!(page.contains("Stage 2") && page.contains("Waits for api#2") && page.contains("Archive…"), "{page}");
    let page = b.get(&format!("/p/api?view=plans&plan={first}&tab=timeline")).await.text;
    assert!(page.contains("Stage 1") && page.contains("Card done") && page.contains("<title>"), "{page}");
    let card = b.get(&format!("/p/api/2?view=plans&plan={first}")).await.text;
    assert!(card.contains("chart-card") && card.contains("card 1 of 2"), "{card}");
    assert!(card.contains(&format!("/p/api?view=plans&amp;plan={first}")), "{card}");

    let missing = b.get("/p/api?view=plans&plan=99").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    b.s.create_project("web", "Web").unwrap();
    assert_eq!(b.get(&format!("/p/web?view=plans&plan={first}")).await.status, StatusCode::NOT_FOUND);
    assert!(b.get("/?view=plans").await.text.contains("Open a project to see its plans."));
}

#[tokio::test]
async fn the_human_ends_archives_and_orders_the_plans() {
    let mut b = Bench::login("plan-archive").await;
    let (first, second) = (draft(&mut b, "First", &[item("One", &[])]), draft(&mut b, "Second", &[item("Two", &[])]));
    let (one, two) = (first.to_string(), second.to_string());
    let items = b.s.plan(first).unwrap().draft().selected();
    b.s.approve_plan(&Actor::Human, first, "", &items, Status::Todo, false).unwrap();

    b.done("/do/plan-waits", &[("plan", &two), ("other", &one), ("on", "true")]).await;
    let page = b.get(&format!("/p/api?view=plans&plan={second}")).await.text;
    assert!(page.contains(&format!("Waits for: #{first}")) && page.contains("aria-checked=\"true\""), "{page}");
    assert!(b.get("/p/api?view=plans").await.text.contains(&format!("Waits for #{first}")));
    b.done("/do/plan-waits", &[("plan", &two), ("other", &one), ("on", "false")]).await;
    assert!(b.s.plan(second).unwrap().waits_on.is_empty());

    let ask = b.get(&format!("/layer/plan-archive?plan={first}")).await.text;
    assert!(ask.contains(&format!("Archive plan #{first}?")), "{ask}");
    let done = b.done("/do/plan-archive", &[("plan", &one), ("on", "true")]).await;
    assert_eq!(done["toast"], format!("Archived plan #{first}"));
    let page = b.get(&format!("/p/api?view=plans&plan={first}")).await.text;
    assert!(page.contains(">Unarchive<") && !page.contains("Archive…"), "{page}");
    assert!(b.get("/p/api?view=plans").await.text.contains("<details class=\"archived\">"));
    let done = b.done("/do/plan-archive", &[("plan", &one), ("on", "false")]).await;
    assert_eq!(done["toast"], format!("Unarchived plan #{first}"));

    assert!(b.get(&format!("/layer/plan-discard?plan={second}")).await.text.contains("You cannot undo this."));
    let done = b.done("/do/plan-discard", &[("plan", &two)]).await;
    assert_eq!(done["open"], "/p/api?view=plans");
    assert!(b.get(&format!("/p/api?view=plans&plan={second}")).await.text.contains("This plan is discarded."));
}

#[tokio::test]
async fn each_field_of_a_draft_saves_itself() {
    let e = Editor::new("draft").await;
    let page = e.page("").await;
    assert!(page.contains("Draft 1") && page.contains("Card 1 · Stage 1") && page.contains("Needed by"), "{page}");
    assert!(!page.contains(SCRIPT) && page.contains("Create 3 cards"));
    let edit = e.page("&item=2&edit=true").await;
    assert!(
        edit.contains("data-saves") && edit.contains("name=\"description\"") && edit.contains(">Done</a>"),
        "{edit}"
    );

    e.set(2, "title", "  Backfill\nthe rows ", false).await;
    e.set(2, "description", "Line 1\nLine 2", false).await;
    e.set(2, "steps", "Read\n\nWrite", false).await;
    e.set(2, "tags", "db, slow", false).await;
    e.set(2, "priority", "1", false).await;
    e.set(2, "comment", &format!("Smaller {SCRIPT}"), false).await;
    let d = e.items()[1].clone();
    assert_eq!((d.item.title.as_str(), d.item.description.as_str()), ("Backfill the rows", "Line 1\nLine 2"));
    assert_eq!(
        (d.item.steps, d.item.tags),
        (vec!["Read".to_string(), "Write".into()], vec!["db".to_string(), "slow".into()])
    );
    assert_eq!((d.item.priority, d.comment), (Some(1), format!("Smaller {SCRIPT}")));
    e.set(2, "priority", "", false).await;
    assert_eq!(e.items()[1].item.priority, None);

    // A card can wait only for a card that does not wait for it.
    e.set(3, "wait", "2", true).await;
    assert_eq!(e.items()[2].item.waits_on, [2]);
    let at = shape(&e.page("").await);
    let cycle =
        [("plan", e.id.as_str()), ("shape", &at), ("item", "1"), ("field", "wait"), ("text", "3"), ("on", "true")];
    assert_eq!(e.b.refused("/do/draft", &cycle).await, "card 1 cannot wait for card 3");
    e.set(3, "wait", "2", false).await;

    e.set(0, "notes", "Fewer cards", false).await;
    e.set(0, "summary", "Use UUIDs", false).await;
    let whole = e.page("&tab=plan").await;
    assert!(whole.contains("Fewer cards</textarea>") && whole.contains("Use UUIDs</textarea>"), "{whole}");
    assert!(whole.contains("Ask for changes (2)"), "{whole}");
    assert!(e.page("&tab=agent").await.contains("The conversation of the agent is not here any more."));

    e.set(3, "skip", "", true).await;
    let page = e.page("").await;
    assert!(
        page.contains("1 left out") && page.contains("Create 2 cards") && page.contains("Create this card"),
        "{page}"
    );

    let bad = [("plan", e.id.as_str()), ("shape", &at), ("item", "1"), ("field", "owner"), ("text", "x")];
    assert_eq!(e.b.refused("/do/draft", &bad).await, "unknown field 'owner'");
    let bad = [("plan", e.id.as_str()), ("shape", &at), ("item", "9"), ("field", "title"), ("text", "x")];
    assert!(e.b.refused("/do/draft", &bad).await.starts_with("The draft changed."));
}

#[tokio::test]
async fn the_cards_of_a_draft_move_and_an_old_page_changes_nothing() {
    let e = Editor::new("draft-list").await;
    let old = shape(&e.page("").await);
    let menu = e.page("").await;
    assert!(menu.contains("Move down") && menu.contains("/layer/draft-remove?"), "{menu}");
    let moved = e.set(1, "down", "", true).await;
    assert_eq!(moved["open"], format!("/p/api?view=plans&plan={}&item=3&edit=true", e.id));
    assert_eq!(e.items()[0].item.title, "Docs");
    // The numbers of the cards are not the ones of the old page.
    let values =
        [("plan", e.id.as_str()), ("shape", old.as_str()), ("item", "1"), ("field", "title"), ("text", "Wrong")];
    assert!(e.b.refused("/do/draft", &values).await.starts_with("The draft changed."));
    assert!(e.items().iter().all(|d| d.item.title != "Wrong"));

    let added = e.set(0, "add", "", false).await;
    assert_eq!(added["open"], format!("/p/api?view=plans&plan={}&item=4&edit=true", e.id));
    let at = shape(&e.page("").await);
    let approve = [("plan", e.id.as_str()), ("shape", at.as_str()), ("status", "todo")];
    let reply = e.b.done("/do/plan-approve", &approve).await;
    assert_eq!((reply["error"].as_str(), reply["open"] == added["open"]), (Some("Card 4 has no title"), true));
    let ask = e.b.get(&format!("/layer/draft-remove?plan={}&shape={at}&item=4", e.id)).await.text;
    assert!(ask.contains("Remove card 4 from the plan?"), "{ask}");
    let removed = e.set(4, "remove", "", false).await;
    assert_eq!(
        (e.items().len(), removed["open"].as_str()),
        (3, Some(&*format!("/p/api?view=plans&plan={}&item=3", e.id)))
    );

    let at = shape(&e.page("").await);
    let approve = [("plan", e.id.as_str()), ("shape", at.as_str()), ("status", "backlog"), ("same_agent", "true")];
    let reply = e.b.done("/do/plan-approve", &approve).await;
    assert_eq!(reply["toast"], "Created 3 cards");
    let cards = e.b.s.list_tasks(None, "status:backlog", None).unwrap();
    assert!(cards.len() == 3 && e.b.s.plan(e.id.parse().unwrap()).unwrap().same_agent);
    assert!(e.b.refused("/do/plan-approve", &approve).await.starts_with("The draft changed."));
}

#[tokio::test]
async fn a_draft_has_the_members_and_the_reviewers_of_the_project() {
    let mut e = Editor::new("draft-team").await;
    let maria = MemberDraft { name: "Maria".into(), choice: AgentChoice::of("codex"), ..Default::default() };
    let maria = e.b.s.create_member(&Actor::Human, "api", maria).unwrap();
    let id = maria.to_string();
    let page = e.page("&edit=true").await;
    assert!(page.contains("draft-member") && page.contains("Maria") && page.contains("Apply to all cards"), "{page}");
    e.set(1, "member", &id, false).await;
    e.set(1, "reviewer", &id, true).await;
    let d = e.items()[0].clone();
    assert!(d.item.member == Some(maria) && d.item.reviewers.is_some());
    assert_eq!(e.set(1, "reviewers-all", "", false).await["toast"], "Reviewers applied to all the cards");
    assert_eq!(e.items()[2].item.reviewers, d.item.reviewers);
    assert!(e.page("").await.contains("Maria"));
    e.set(1, "reviewers", "", false).await;
    e.set(1, "member", "", false).await;
    let d = e.items()[0].clone();
    assert!(d.item.member.is_none() && d.item.reviewers.is_none());
    let at = shape(&e.page("").await);
    let other = [("plan", e.id.as_str()), ("shape", at.as_str()), ("item", "1"), ("field", "member"), ("text", "99")];
    assert_eq!(e.b.refused("/do/draft", &other).await, "this member is not in the team");
}

#[tokio::test]
async fn a_new_draft_of_the_agent_shows_its_changes() {
    let mut e = Editor::new("draft-news").await;
    let id = e.id.parse().unwrap();
    let agent = Actor::Agent("fake".into());
    e.set(1, "comment", "Smaller", false).await;
    let draft = e.b.s.plan(id).unwrap().draft();
    e.b.s.ask_plan_changes(&Actor::Human, id, &draft).unwrap();
    assert!(e.b.get("/p/api?view=inbox").await.text.contains("You asked the agent for changes."));
    let page = e.page("").await;
    assert!(page.contains("Sent to the agent") && page.contains("Ask again"), "{page}");

    let new = |title: &str, was| PlanItem { was: Some(was), ..item(title, &[]) };
    let items = [new("Schema v2", 1), item("Added", &[])];
    e.b.s.propose_plan(&agent, id, None, &items).unwrap();
    let page = e.page("").await;
    assert!(page.contains("New draft: 1 new · 1 changed · 2 removed") && page.contains("Got it"), "{page}");
    assert!(page.contains("What the agent changed") && page.contains("+ Schema v2"), "{page}");
    assert!(!e.page("&seen=2").await.contains("New draft:"));
    assert!(e.page("&tab=plan").await.contains("Removed in the last draft"));

    // The changes of the human stay until they use the new draft.
    e.set(1, "title", "Mine", false).await;
    e.b.s.propose_plan(&agent, id, None, &[item("Theirs", &[])]).unwrap();
    let page = e.page("").await;
    assert!(page.contains("Use the new draft") && page.contains("Mine"), "{page}");
    e.b.done("/do/draft-new", &[("plan", &e.id)]).await;
    assert_eq!(e.items()[0].item.title, "Theirs");
}

#[cfg(unix)]
#[tokio::test]
async fn an_agent_makes_a_plan_and_a_failed_plan_starts_again() {
    let mut b = Bench::login("plan-agent").await;
    let start = |agent: &'static str, goal: &'static str| [("project", "api"), ("agent", agent), ("goal", goal)];
    std::fs::write(b.dir.join("config.toml"), "custom_agent = \"fake\"\ndefault_agent = \"fake\"\n").unwrap();
    assert_eq!(b.refused("/do/plan", &start("fake", "A goal")).await, "Link the repository folder first");
    with_agent(&mut b).await;
    let dialog = b.get("/layer/plan?project=api").await.text;
    assert!(dialog.contains("Plan with an agent: The API") && dialog.contains("plan-goal:api"), "{dialog}");
    assert!(b.get("/layer/plan?project=api&agent=fake").await.text.contains("No card is created before you approve"));
    b.refused("/do/plan", &start("fake", " ")).await;
    let started = b.done("/do/plan", &start("fake", "A goal")).await;
    assert_eq!(started["open"], "/p/api?view=plans&plan=1");
    let page = b.get("/p/api?view=plans&plan=1").await.text;
    assert!(page.contains("The agent makes the plan") && page.contains("data-talk="), "{page}");
    assert!(b.get("/p/api?view=plans").await.text.contains("Planning"));

    b.s.fail_plan(1, "the agent <ended>").unwrap();
    b.sql("UPDATE agent_sessions SET ended_at = unixepoch()");
    let page = b.get("/p/api?view=plans&plan=1").await.text;
    assert!(page.contains("The agent did not send a plan") && page.contains("the agent &lt;ended&gt;"), "{page}");
    assert!(b.get("/?view=inbox").await.text.contains("The plan failed:"));
    b.done("/do/plan-retry", &[("plan", "1"), ("fresh", "false")]).await;
    assert_eq!(b.s.plan(1).unwrap().state, PlanState::Planning);

    // The agent gets the comments in a new conversation, because the first one ended.
    b.s.propose_plan(&Actor::Agent("fake".into()), 1, None, &[item("One", &[])]).unwrap();
    b.sql("UPDATE agent_sessions SET ended_at = unixepoch()");
    let at = shape(&b.get("/p/api?view=plans&plan=1").await.text);
    let ask = [("plan", "1"), ("shape", at.as_str())];
    assert_eq!(b.refused("/do/draft-ask", &ask).await, "There is nothing new for the agent.");
    let values = [("plan", "1"), ("shape", at.as_str()), ("item", "0"), ("field", "notes"), ("text", "Two cards")];
    b.done("/do/draft", &values).await;
    assert_eq!(b.done("/do/draft-ask", &ask).await["open"], "/p/api?view=plans&plan=1&tab=agent");
    let page = b.get("/p/api?view=plans&plan=1&tab=agent").await.text;
    assert!(page.contains("The agent changes the draft") && page.contains("Show the agent"), "{page}");

    // An agent with no conversation opens in a terminal, and the browser has none.
    let config = std::fs::read_to_string(b.dir.join("config.toml")).unwrap().replace("acp =", "acp_off =");
    std::fs::write(b.dir.join("config.toml"), config).unwrap();
    assert!(b.refused("/do/plan", &start("fake", "Other")).await.contains("opens in a terminal"));
    assert_eq!(b.s.open_plans().unwrap().len(), 1);
}

#[tokio::test]
async fn a_conversation_of_the_project_shows_its_plan() {
    let mut b = Bench::login("plan-chat").await;
    b.sql(
        "INSERT INTO agent_sessions (project_id, kind, agent, session, folder, created_at, started_at, acp, turn, title)
         VALUES (1, 'chat', 'fake', 's', '/', 1, unixepoch(), 1, 'idle', 'Chat')",
    );
    let plan = b.s.start_chat_plan(&Actor::Agent("fake".into()), 1, "The goal").unwrap().id;
    let line = |b: &str| b.contains(&format!("Plan #{plan} · the agent writes the draft")) && b.contains("Open plan");
    assert!(line(&b.get("/p/api?view=chats&talk=1").await.text));
    let page = b.get(&format!("/p/api?view=plans&plan={plan}")).await.text;
    assert!(page.contains("data-talk=\"1\""), "{page}");
}
