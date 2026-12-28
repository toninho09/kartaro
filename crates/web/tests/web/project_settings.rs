//! The settings of a project: what the browser changes, the questions before agents start, and what it only shows.

use kartaro_core::config::{self, RunMode};
use kartaro_core::forge::Delivery;
use serde_json::Value;

use super::*;

const PAGES: [&str; 8] = ["project", "workflow", "team", "budget", "server", "sandbox", "memory", "columns"];

async fn tab(b: &Bench, name: &str) -> String {
    let reply = b.get(&format!("/p/api?view=settings&tab={name}")).await;
    assert_eq!(reply.status, StatusCode::OK, "{name}: {}", reply.text);
    reply.text
}

async fn set(b: &Bench, field: &str, item: &str, text: &str) -> Value {
    b.done("/do/setting", &[("project", "api"), ("field", field), ("item", item), ("text", text)]).await
}

async fn refused(b: &Bench, field: &str, item: &str, text: &str) -> String {
    b.refused("/do/setting", &[("project", "api"), ("field", field), ("item", item), ("text", text)]).await
}

async fn question(b: &Bench, field: &str, item: &str) -> String {
    let query = kartaro_web_query(&[("project", "api"), ("field", field), ("item", item)]);
    let reply = b.get(&format!("/layer/setting?{query}")).await;
    assert_eq!(reply.status, StatusCode::OK, "{field}: {}", reply.text);
    reply.text
}

fn kartaro_web_query(values: &[(&str, &str)]) -> String {
    serde_urlencoded::to_string(values).unwrap()
}

/// The browser shows only the agent CLIs that the computer has and that are connected. This config shows two of them
/// on each computer.
fn has_agents(b: &Bench) {
    let command = |bin: &str| format!("[agent_commands.{bin}]\nheadless = \"{bin} {{prompt}}\"\n");
    let config = format!("shown_agents = [\"claude\", \"codex\"]\n{}{}", command("claude"), command("codex"));
    std::fs::write(b.dir.join("config.toml"), config).unwrap();
}

#[tokio::test]
async fn each_page_of_a_project_opens_and_escapes_its_texts() {
    let mut b = Bench::login("project-pages").await;
    let me = Actor::Human;
    b.s.rename_project("api", &format!("Api {SCRIPT}")).unwrap();
    b.s.set_project_instructions(&me, "api", SCRIPT).unwrap();
    b.s.add_note(&me, "api", SCRIPT).unwrap();
    b.s.add_note(&Actor::Agent("fake".into()), "api", &format!("Idea {SCRIPT}")).unwrap();
    let choice = AgentChoice::of("claude");
    let draft = MemberDraft { name: format!("Ana {SCRIPT}"), use_for: SCRIPT.into(), choice, ..Default::default() };
    let ana = b.s.create_member(&me, "api", draft).unwrap();
    b.s.add_member_note(&me, ana, SCRIPT).unwrap();
    let mut wf = b.s.workflow("api").unwrap();
    wf.review_name = SCRIPT.into();
    wf.work.prompt = format!("{{ref}} {SCRIPT}");
    b.s.set_workflow(&me, "api", wf).unwrap();
    for name in PAGES {
        let page = tab(&b, name).await;
        assert!(page.contains(&format!("id=\"settings-{name}-api\"")) && !page.contains(SCRIPT), "{name}: {page}");
    }
    let memory = b.get(&format!("/p/api?view=settings&tab=team&item={ana}")).await.text;
    assert!(memory.contains("Memory of Ana") && !memory.contains(SCRIPT), "{memory}");
    // The first page of a project is its own one, and the pages of Kartaro are there too.
    let first = b.get("/p/api?view=settings").await.text;
    assert!(first.contains("id=\"settings-project-api\"") && first.contains("tab=integrations"), "{first}");
    assert!(tab(&b, "general").await.contains("id=\"settings-general-\""));
    // With no project, the pages of a project do not exist.
    assert_eq!(b.get("/?view=settings&tab=workflow").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_page_of_a_project_changes_it() {
    let b = Bench::login("project-write").await;
    set(&b, "name", "", "New name").await;
    set(&b, "icon", "", "rocket").await;
    set(&b, "color", "", kartaro_core::PROJECT_COLORS[1]).await;
    set(&b, "pause", "", "on").await;
    set(&b, "finish", "", "on").await;
    set(&b, "wip-limit", "", "3").await;
    set(&b, "instructions", "", "Use make.").await;
    let p = b.s.project("api").unwrap();
    assert_eq!((p.name.as_str(), p.icon.as_str(), p.wip_limit), ("New name", "rocket", 3));
    assert_eq!((p.paused, p.agents_can_finish, p.instructions.as_str()), (true, true, "Use make."));
    assert!(refused(&b, "wip-limit", "", "-1").await.contains("0 or more"));
    assert!(!refused(&b, "icon", "", "none").await.is_empty());

    // The place in the switcher.
    b.done("/do/setting", &[("field", "group"), ("item", ""), ("text", "Work")]).await;
    let gui = |b: &Bench| config::read(&b.dir).unwrap().gui;
    set(&b, "place", "", "group:Work").await;
    assert_eq!(gui(&b).group_of("api"), Some("Work"));
    set(&b, "place", "", "pinned").await;
    set(&b, "place", "", "pinned").await;
    assert!(gui(&b).is_pinned("api"));
    set(&b, "place", "", "none").await;
    assert!(!gui(&b).is_pinned("api") && gui(&b).group_of("api").is_none());
    assert!(refused(&b, "place", "", "group:Other").await.contains("does not exist"));

    // The columns. The default list is not in the file.
    set(&b, "column", "backlog", "off").await;
    set(&b, "column-order", "doing", "-1").await;
    let columns = gui(&b).columns_for("api");
    assert!(!columns.contains(&Status::Backlog) && columns[0] == Status::Doing, "{columns:?}");
    set(&b, "column-order", "doing", "1").await;
    set(&b, "column", "backlog", "on").await;
    assert!(gui(&b).columns.is_empty());
    for status in Status::ALL.into_iter().skip(1) {
        set(&b, "column", status.as_str(), "off").await;
    }
    assert!(refused(&b, "column", Status::ALL[0].as_str(), "off").await.contains("at least one column"));

    // The budget.
    set(&b, "limit", "card-cost", "1,50").await;
    set(&b, "limit", "day-tokens", "250k").await;
    let wf = b.s.workflow("api").unwrap();
    assert_eq!((wf.card_cost_cents, wf.day_tokens), (150, 250_000));
    assert!(tab(&b, "budget").await.contains("value=\"1.50\""));
    assert!(refused(&b, "limit", "card-cost", "much").await.contains("dollars"));

    set(&b, "archived", "", "on").await;
    assert!(b.s.project("api").unwrap().archived);
    set(&b, "archived", "", "off").await;
    // Only the key of the project deletes it.
    let dialog = question(&b, "delete", "").await;
    assert!(dialog.contains("its comments and its files go away"), "{dialog}");
    assert!(refused(&b, "delete", "", "yes").await.contains("Type api"));
    let reply = set(&b, "delete", "", "api").await;
    assert_eq!(reply["open"], "/");
    assert!(b.s.project("api").is_err() && gui(&b).columns.is_empty());
}

#[tokio::test]
async fn the_browser_does_not_change_what_runs_on_the_computer() {
    let mut b = Bench::login("project-refused").await;
    let me = Actor::Human;
    b.s.set_check(&me, "api", "make check", 60).unwrap();
    let before = serde_json::to_string(&b.s.project("api").unwrap()).unwrap();
    for field in ["check-command", "setup-command", "sandbox", "command", "custom-agent", "skip-permissions"] {
        assert!(refused(&b, field, "", "touch /tmp/x").await.contains("only the Kartaro app"), "{field}");
    }
    assert!(refused(&b, "other", "", "x").await.contains("unknown setting"));
    assert_eq!(serde_json::to_string(&b.s.project("api").unwrap()).unwrap(), before);
    assert!(tab(&b, "project").await.contains("make check"));
    // The name of an agent is a program, so it must be a known one.
    let bad = [("project", "api"), ("of", "work"), ("agent", "sh -c 'touch /tmp/x'")];
    assert!(b.refused("/do/workflow-agent", &bad).await.contains("unknown agent"));
    let bad = [("project", "api"), ("id", "0"), ("of", "member"), ("name", "Ana"), ("agent", "/bin/sh")];
    assert!(b.refused("/do/member", &bad).await.contains("unknown agent"));
    assert!(refused(&b, "base-branch", "", "--upload-pack=x").await.contains("no branch"));
    assert!(b.s.team("api").unwrap().is_empty());
}

#[tokio::test]
async fn a_stage_with_ready_cards_asks_before_it_starts_agents() {
    let b = Bench::login("project-stages").await;
    b.done("/do/move", &[("cards", "api#1"), ("status", "todo")]).await;
    let ready = b.s.count_rule_cards("api", RuleKind::Work).unwrap();
    assert!(ready > 0);
    let reply = set(&b, "stage", "work", "on").await;
    let layer = reply["layer"].as_str().unwrap().to_string();
    assert!(!b.s.workflow("api").unwrap().work.enabled);
    let dialog = b.get(&layer).await.text;
    assert!(dialog.contains("will start agents now") && dialog.contains("stage-now"), "{dialog}");
    set(&b, "stage-now", "work", "on").await;
    assert!(b.s.workflow("api").unwrap().work.enabled);
    // No question for a stop, or for a stage with no cards.
    assert!(set(&b, "stage", "work", "off").await.get("layer").is_none());
    assert!(set(&b, "stage", "review", "on").await.get("layer").is_none());
    set(&b, "stage", "review", "off").await;

    let reply = set(&b, "autonomy", "", "Assisted").await;
    let dialog = b.get(reply["layer"].as_str().unwrap()).await.text;
    assert!(dialog.contains("Set the autonomy to Assisted?") && dialog.contains("autonomy-now"), "{dialog}");
    assert_ne!(b.s.autonomy("api").unwrap(), Some(Autonomy::Assisted));
    set(&b, "autonomy-now", "Assisted", "Assisted").await;
    assert_eq!(b.s.autonomy("api").unwrap(), Some(Autonomy::Assisted));
    set(&b, "autonomy", "", "Off").await;
    assert_eq!(b.s.autonomy("api").unwrap(), Some(Autonomy::Off));
}

#[tokio::test]
async fn the_page_of_the_workflow_changes_each_stage() {
    let b = Bench::login("project-workflow").await;
    has_agents(&b);
    let wf = |b: &Bench| b.s.workflow("api").unwrap();
    for (field, item, text) in [
        ("plan-same-agent", "", "on"),
        ("keep-conversation", "", "off"),
        ("auto-approve", "", "on"),
        ("stage-mode", "work", "headless"),
        ("stage-prompt", "work", "Work on {ref}"),
        ("concurrency", "", "parallel"),
        ("max-parallel", "", "4"),
        ("max-runs", "", "9"),
        ("review-rounds", "", "2"),
        ("reviewer-add", "", ""),
        ("reviewer-add", "", ""),
        ("reviewer-name", "review", "Security"),
        ("review-order", "", "parallel"),
    ] {
        set(&b, field, item, text).await;
    }
    let w = wf(&b);
    assert!(w.plan_same_agent && !w.keep_conversation && w.auto_approve);
    assert_eq!((w.work.mode, w.work.prompt.as_str()), (Some(RunMode::Headless), "Work on {ref}"));
    assert_eq!((w.concurrency, w.max_parallel, w.max_runs, w.review_rounds), (Concurrency::Parallel, 4, 9, 2));
    let names: Vec<_> = w.reviewers().iter().map(|r| r.name.clone()).collect();
    assert_eq!(
        (names, w.review_order),
        (vec!["Security".into(), "Reviewer 2".into(), "Reviewer 3".into()], ReviewOrder::Parallel)
    );
    assert!(refused(&b, "max-parallel", "", "99").await.contains("must be"));
    assert!(refused(&b, "stage-mode", "work", "shell").await.contains("not one of the choices"));

    // The other reviewers move, get their agent and go away. The first one stays.
    let ids: Vec<i64> = w.extra_reviewers.iter().map(|r| r.id).collect();
    set(&b, "reviewer-order", &ids[1].to_string(), "-1").await;
    assert_eq!(wf(&b).extra_reviewers[0].id, ids[1]);
    let of = format!("reviewer.{}", ids[1]);
    b.done("/do/workflow-agent", &[("project", "api"), ("of", &of), ("agent", "claude"), ("model", "opus")]).await;
    assert_eq!(wf(&b).extra_reviewers[0].choice.model, "opus");
    set(&b, "reviewer-remove", &ids[1].to_string(), "").await;
    assert!(refused(&b, "reviewer-remove", &ids[1].to_string(), "").await.contains("does not exist now"));
    assert!(refused(&b, "reviewer-remove", "0", "").await.contains("does not exist now"));

    // An own prompt goes back to the default after a question.
    assert!(question(&b, "stage-prompt", "work").await.contains("Restore the default prompt?"));
    set(&b, "stage-prompt", "work", "").await;
    assert_eq!(wf(&b).work.prompt, "");

    // The rows of "Agents by card".
    for (tag, priority) in [("ui", ""), ("", "0")] {
        let values = [("project", "api"), ("of", "route"), ("tag", tag), ("priority", priority), ("agent", "claude")];
        b.done("/do/workflow-agent", &values).await;
    }
    let row = serde_json::to_string(&wf(&b).routes[1]).unwrap();
    assert!(tab(&b, "workflow").await.contains("#ui"));
    set(&b, "route-order", &row, "-1").await;
    assert_eq!(wf(&b).routes[0].priority, Some(0));
    assert!(question(&b, "route-remove", &row).await.contains("Its cards go to the next row"));
    set(&b, "route-remove", &row, "").await;
    assert_eq!(wf(&b).routes.len(), 1);
    assert!(refused(&b, "route-remove", &row, "").await.contains("does not exist now"));

    // The dialog of an agent, with the fields of another one. The reserve agent can be none.
    let dialog = b.get("/layer/workflow-agent?project=api&of=reserve").await.text;
    assert!(dialog.contains("None: wait for the reset"), "{dialog}");
    b.done("/do/workflow-agent", &[("project", "api"), ("of", "reserve"), ("agent", "codex")]).await;
    assert_eq!(wf(&b).reserve.agent, "codex");
    b.done("/do/workflow-agent", &[("project", "api"), ("of", "reserve"), ("agent", "")]).await;
    assert_eq!(wf(&b).reserve.agent, "");
    let part = b.get("/layer/workflow-fields?project=api&of=work&agent=claude").await;
    assert!(part.status == StatusCode::OK && part.text.contains("Effort"), "{}", part.text);
}

#[tokio::test]
async fn a_member_and_its_notes_change_in_the_browser() {
    let mut b = Bench::login("project-team").await;
    has_agents(&b);
    assert!(b.get("/layer/member?project=api&id=0&of=member").await.text.contains("New member"));
    let ana = [
        ("project", "api"),
        ("id", "0"),
        ("of", "member"),
        ("name", "Ana"),
        ("use_for", "The database"),
        ("guideline", "Small steps"),
        ("agent", "claude"),
        ("model", "opus"),
    ];
    b.done("/do/member", &ana).await;
    let m = b.s.team("api").unwrap().remove(0);
    let id = m.id.to_string();
    assert_eq!((m.name.as_str(), m.guideline.as_str(), m.choice.model.as_str()), ("Ana", "Small steps", "opus"));
    // The reserve agent has its own dialog, and the other values stay.
    b.done("/do/member", &[("project", "api"), ("id", &id), ("of", "reserve"), ("agent", "codex")]).await;
    let m = b.s.member(m.id).unwrap();
    assert_eq!((m.reserve.agent.as_str(), m.name.as_str(), m.choice.agent.as_str()), ("codex", "Ana", "claude"));
    let page = tab(&b, "team").await;
    assert!(page.contains("The database") && page.contains("Reserve: "), "{page}");

    // The notes. A text that the member changed or deleted during the edit is not lost.
    set(&b, "member-note-add", &id, "First").await;
    let agent_text = |b: &mut Bench, text: &str| {
        let n = b.s.member_notes(m.id).unwrap().remove(0);
        b.s.update_member_note(&Actor::Human, m.id, n.id, text).unwrap();
    };
    let n = b.s.member_notes(m.id).unwrap().remove(0);
    let name = |updated: i64| format!("{}.{}.{updated}", n.member, n.id);
    assert!(question(&b, "member-note", &name(n.updated_at)).await.contains("First"));
    assert_eq!(set(&b, "member-note", &name(n.updated_at), "Second").await["toast"], "Saved the note");
    agent_text(&mut b, "Of the member");
    let reply = set(&b, "member-note", &name(0), "Third").await;
    assert!(reply["toast"].as_str().unwrap().contains("changed during your edit"), "{reply}");
    let page = b.get(&format!("/p/api?view=settings&tab=team&item={id}")).await.text;
    assert!(page.contains("Third") && page.contains("Of the member"), "{page}");
    set(&b, "member-note-delete", &name(0), "").await;
    set(&b, "member-note-delete", &name(0), "").await;
    let reply = set(&b, "member-note", &name(0), "Fourth").await;
    assert!(reply["toast"].as_str().unwrap().contains("is a new note"), "{reply}");
    assert_eq!(b.s.member_notes(m.id).unwrap()[0].body, "Fourth");

    // An archived member only shows its notes.
    assert!(question(&b, "member-archive", &id).await.contains("Archive Ana?"));
    set(&b, "member-archive", &id, "").await;
    let page = b.get(&format!("/p/api?view=settings&tab=team&item={id}")).await.text;
    assert!(page.contains("you can only read its memory") && !page.contains("member-note-add"), "{page}");
    set(&b, "member-restore", &id, "").await;
    assert_eq!(b.s.team("api").unwrap().len(), 1);
}

#[tokio::test]
async fn the_memory_and_the_git_server_of_a_project() {
    let mut b = Bench::login("project-memory").await;
    b.done("/do/note", &[("project", "api"), ("text", "Use make")]).await;
    b.s.add_note(&Actor::Agent("fake".into()), "api", "An idea").unwrap();
    let page = tab(&b, "memory").await;
    assert!(page.contains("Suggestions of the agents") && page.contains("Use make"), "{page}");
    let note = b.s.memory("api").unwrap().remove(0);
    let dialog = b.get(&format!("/layer/note?id={}&project=api", note.id)).await.text;
    assert!(dialog.contains("Edit the note") && dialog.contains("Use make"), "{dialog}");
    b.done("/do/note-accept", &[("id", &note.id.to_string()), ("text", "Use make check")]).await;
    assert_eq!(b.s.memory("api").unwrap()[0].body, "Use make check");
    let idea = b.s.pending_notes().unwrap().remove(0).id.to_string();
    assert!(question(&b, "note-delete", &idea).await.contains("Discard the suggestion?"));
    assert!(question(&b, "note-delete", &note.id.to_string()).await.contains("Delete the note?"));

    // A request needs a server first.
    assert!(refused(&b, "server-delivery", "", "request").await.contains("git server first"));
    let server = [("project", "api"), ("host", "github.com"), ("path", "ana/api")];
    b.done("/do/server", &server).await;
    set(&b, "server-delivery", "", "request").await;
    set(&b, "server-open", "", "done").await;
    set(&b, "server-problem", "", "agent").await;
    set(&b, "server-draft", "", "on").await;
    let s = b.s.forge("api").unwrap();
    assert_eq!((s.delivery, s.kind, s.draft), (Delivery::Request, Some(kartaro_core::forge::ForgeKind::GitHub), true));
    let bad =
        [("project", "api"), ("host", "github.com"), ("path", "ana/api"), ("branch", "fixed"), ("remote", "origin")];
    assert!(b.refused("/do/server", &bad).await.contains("{number}"));
    assert!(b.refused("/do/server", &[("project", "api"), ("host", "-x"), ("path", "ana/api")]).await.contains("host"));
}
