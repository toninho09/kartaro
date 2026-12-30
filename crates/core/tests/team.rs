//! The rules of the team of a project (P-130).

#![allow(clippy::unwrap_used)]

use kartaro_core::*;

fn setup() -> Service {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s.create_project("web", "Web").unwrap();
    s
}

fn draft(name: &str) -> MemberDraft {
    MemberDraft { name: name.into(), choice: AgentChoice::of("claude"), ..Default::default() }
}

fn names(members: &[Member]) -> Vec<&str> {
    members.iter().map(|m| m.name.as_str()).collect()
}

#[test]
fn the_human_creates_and_changes_a_member() {
    let mut s = setup();
    let choice = AgentChoice {
        agent: " claude ".into(),
        model: "opus ".into(),
        effort: "high".into(),
        profile: "rev".into(),
        ..Default::default()
    };
    let new = MemberDraft {
        name: " Ana ".into(),
        use_for: " Backend ".into(),
        choice,
        guideline: " Write tests. ".into(),
        ..Default::default()
    };
    let id = s.create_member(&Actor::Human, "api", new).unwrap();
    let ana = s.member(id).unwrap();
    assert_eq!((ana.project.as_str(), ana.name.as_str()), ("api", "Ana"));
    assert_eq!((ana.use_for.as_str(), ana.guideline.as_str()), ("Backend", "Write tests."));
    assert_eq!((ana.choice.agent.as_str(), ana.choice.model.as_str()), ("claude", "opus"));
    assert_eq!((ana.choice.effort.as_str(), ana.choice.profile.as_str()), ("high", "rev"));
    assert_eq!(ana.archived_at, None);

    let seq = s.last_seq().unwrap();
    s.update_member(&Actor::Human, id, draft("ANA")).unwrap();
    let ana = s.member(id).unwrap();
    assert_eq!((ana.name.as_str(), ana.choice, ana.guideline.as_str()), ("ANA", AgentChoice::of("claude"), ""));
    let events = s.events_since(seq).unwrap().unwrap();
    assert_eq!(events.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["project.team"]);
    assert!(matches!(s.member(id + 1), Err(Error::NotFound(_))));
    assert!(matches!(s.update_member(&Actor::Human, id + 1, draft("Bo")), Err(Error::NotFound(_))));
}

#[test]
fn a_member_has_valid_texts() {
    let mut s = setup();
    let ok = MemberDraft {
        name: "é".repeat(MAX_MEMBER_NAME_CHARS),
        use_for: "é".repeat(MAX_USE_FOR_CHARS),
        guideline: "a".repeat(MAX_GUIDELINE_BYTES),
        ..draft("")
    };
    let id = s.create_member(&Actor::Human, "api", ok).unwrap();
    let bad_word = |choice| MemberDraft { choice, ..draft("Bo") };
    let cases = [
        (draft("  "), "name is empty"),
        (draft(&"a".repeat(MAX_MEMBER_NAME_CHARS + 1)), "at most 40 characters"),
        (MemberDraft { use_for: "a".repeat(MAX_USE_FOR_CHARS + 1), ..draft("Bo") }, "at most 200 characters"),
        (MemberDraft { guideline: "a".repeat(MAX_GUIDELINE_BYTES + 1), ..draft("Bo") }, "at most 8 KiB"),
        (bad_word(AgentChoice::default()), "select an agent"),
        (bad_word(AgentChoice { model: "a b".into(), ..AgentChoice::of("claude") }), "not a model name"),
        (bad_word(AgentChoice { effort: "-x".into(), ..AgentChoice::of("claude") }), "not an effort"),
        (bad_word(AgentChoice { profile: "a;b".into(), ..AgentChoice::of("claude") }), "not an agent profile"),
    ];
    for (bad, part) in cases {
        for result in
            [s.create_member(&Actor::Human, "api", bad.clone()).map(|_| ()), s.update_member(&Actor::Human, id, bad)]
        {
            let error = result.unwrap_err().to_string();
            assert!(error.contains(part), "{error}");
        }
    }
    assert_eq!(s.team("api").unwrap().len(), 1);
}

#[test]
fn a_name_is_unique_in_the_active_team_of_a_project() {
    let mut s = setup();
    let first = s.create_member(&Actor::Human, "api", draft("Ágata")).unwrap();
    let other = s.create_member(&Actor::Human, "api", draft("Bo")).unwrap();
    s.create_member(&Actor::Human, "web", draft("Ágata")).unwrap();
    for result in [
        s.create_member(&Actor::Human, "api", draft(" ágata ")).map(|_| ()),
        s.update_member(&Actor::Human, other, draft("ÁGATA")),
    ] {
        assert!(result.unwrap_err().to_string().contains("active member with the name"));
    }

    s.archive_member(&Actor::Human, first).unwrap();
    assert_eq!(names(&s.team("api").unwrap()), ["Bo"]);
    assert_eq!(names(&s.archived_team("api").unwrap()), ["Ágata"]);
    assert!(s.member(first).unwrap().archived_at.is_some());
    let second = s.create_member(&Actor::Human, "api", draft("ágata")).unwrap();
    let error = s.restore_member(&Actor::Human, first).unwrap_err().to_string();
    assert!(error.contains("active member with the name 'Ágata'"), "{error}");

    s.archive_member(&Actor::Human, second).unwrap();
    s.restore_member(&Actor::Human, first).unwrap();
    assert_eq!(names(&s.team("api").unwrap()), ["Ágata", "Bo"]);
    assert_eq!(names(&s.archived_team("api").unwrap()), ["ágata"]);
    assert_eq!(s.member(first).unwrap().archived_at, None);
}

#[test]
fn an_agent_cannot_change_the_team() {
    let mut s = setup();
    let id = s.create_member(&Actor::Human, "api", draft("Ana")).unwrap();
    let agent = Actor::Agent("claude".into());
    for result in [
        s.create_member(&agent, "api", draft("Bo")).map(|_| ()),
        s.update_member(&agent, id, draft("Bo")),
        s.archive_member(&agent, id),
        s.restore_member(&agent, id),
    ] {
        assert!(matches!(result, Err(Error::Forbidden(_))));
    }
    assert_eq!(names(&s.team("api").unwrap()), ["Ana"]);
}

#[test]
fn a_limited_connection_has_only_the_team_of_its_project() {
    let mut s = setup();
    let own = s.create_member(&Actor::Human, "api", draft("Ana")).unwrap();
    let other = s.create_member(&Actor::Human, "web", draft("Bo")).unwrap();
    s.restrict("api").unwrap();
    assert_eq!(names(&s.team("api").unwrap()), ["Ana"]);
    s.member(own).unwrap();
    for result in [
        s.team("web").map(|_| ()),
        s.archived_team("web").map(|_| ()),
        s.member(other).map(|_| ()),
        s.create_member(&Actor::Human, "web", draft("Cy")).map(|_| ()),
        s.update_member(&Actor::Human, other, draft("Cy")),
        s.archive_member(&Actor::Human, other),
        s.restore_member(&Actor::Human, other),
    ] {
        assert!(matches!(result, Err(Error::Forbidden(_))));
    }
}

fn bodies(s: &Service, member: i64) -> Vec<String> {
    s.member_notes(member).unwrap().into_iter().map(|n| n.body).collect()
}

/// Two members of `api`, and an agent.
fn two_members() -> (Service, i64, i64, Actor) {
    let mut s = setup();
    let ana = s.create_member(&Actor::Human, "api", draft("Ana")).unwrap();
    let bo = s.create_member(&Actor::Human, "api", draft("Bo")).unwrap();
    (s, ana, bo, Actor::Agent("claude".into()))
}

#[test]
fn a_member_writes_its_memory_and_the_history_has_each_change() {
    let (mut s, ana, bo, agent) = two_members();
    let mine = s.add_member_note(&agent, ana, "  Use tabs ").unwrap();
    let theirs = s.add_member_note(&Actor::Human, ana, "No new dependency").unwrap();
    let note = &s.member_notes(ana).unwrap()[0];
    assert_eq!((note.member, note.body.as_str(), note.author.as_str()), (ana, "Use tabs", "claude"));

    let seq = s.last_seq().unwrap();
    s.update_member_note(&agent, ana, theirs, "Few dependencies").unwrap();
    s.delete_member_note(&agent, ana, theirs).unwrap();
    let events = s.events_since(seq).unwrap().unwrap();
    assert_eq!(events.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["project.team", "project.team"]);
    s.update_member_note(&Actor::Human, ana, mine, "Use spaces").unwrap();
    assert_eq!(bodies(&s, ana), ["Use spaces"]);
    assert!(bodies(&s, bo).is_empty() && s.memory("api").unwrap().is_empty());

    let history = s.member_note_history(ana).unwrap();
    let lines: Vec<_> = history
        .iter()
        .map(|c| (c.note, c.actor.as_str(), c.action, c.old_body.as_deref(), c.new_body.as_deref()))
        .collect();
    assert_eq!(
        lines,
        [
            (mine, "human", NoteAction::Change, Some("Use tabs"), Some("Use spaces")),
            (theirs, "claude", NoteAction::Delete, Some("Few dependencies"), None),
            (theirs, "claude", NoteAction::Change, Some("No new dependency"), Some("Few dependencies")),
            (theirs, "human", NoteAction::Add, None, Some("No new dependency")),
            (mine, "claude", NoteAction::Add, None, Some("Use tabs")),
        ]
    );
    assert!(s.member_note_history(bo).unwrap().is_empty());
}

#[test]
fn a_write_refuses_a_note_of_another_member() {
    let (mut s, ana, bo, agent) = two_members();
    let note = s.add_member_note(&agent, ana, "Mine").unwrap();
    for actor in [&agent, &Actor::Human] {
        for result in [s.update_member_note(actor, bo, note, "x"), s.delete_member_note(actor, bo, note)] {
            assert!(matches!(result, Err(Error::Forbidden(_))));
        }
    }
    assert!(matches!(s.delete_member_note(&agent, ana, note + 1), Err(Error::NotFound(_))));
    assert!(matches!(s.add_member_note(&agent, bo + 1, "x"), Err(Error::NotFound(_))));
    assert_eq!(bodies(&s, ana), ["Mine"]);
    assert_eq!(s.member_note_history(ana).unwrap().len(), 1);
}

#[test]
fn the_memory_of_a_member_has_limits() {
    let (mut s, ana, bo, agent) = two_members();
    let first = s.add_member_note(&agent, ana, "a").unwrap();
    s.add_member_note(&agent, bo, "b").unwrap();
    for (body, part) in [
        ("  ".to_string(), "the note is empty"),
        ("é".repeat(MAX_NOTE_CHARS + 1), "at most 1000 characters"),
        (" a ".to_string(), "this note already"),
    ] {
        let error = s.add_member_note(&agent, ana, &body).unwrap_err().to_string();
        assert!(error.contains(part), "{error}");
    }
    // The same text is free in the list of another member.
    s.add_member_note(&agent, bo, "a").unwrap();
    for i in 0..MAX_MEMORY_BYTES / MAX_NOTE_CHARS {
        s.add_member_note(&agent, ana, &format!("{i:x>width$}", width = MAX_NOTE_CHARS)).unwrap();
    }
    let big = "y".repeat(MAX_NOTE_CHARS);
    for result in [s.add_member_note(&agent, ana, &big).map(|_| ()), s.update_member_note(&agent, ana, first, &big)] {
        assert!(result.unwrap_err().to_string().contains("delete or shorten a note"));
    }
    s.update_member_note(&agent, ana, first, "a").unwrap();
}

#[test]
fn an_archived_member_keeps_the_notes_and_takes_no_write() {
    let (mut s, ana, _, agent) = two_members();
    let note = s.add_member_note(&agent, ana, "Keep").unwrap();
    s.archive_member(&Actor::Human, ana).unwrap();
    for actor in [&agent, &Actor::Human] {
        for result in [
            s.add_member_note(actor, ana, "x").map(|_| ()),
            s.update_member_note(actor, ana, note, "x"),
            s.delete_member_note(actor, ana, note),
        ] {
            assert!(result.unwrap_err().to_string().contains("the member is archived"));
        }
    }
    assert_eq!(bodies(&s, ana), ["Keep"]);
    s.restore_member(&Actor::Human, ana).unwrap();
    assert_eq!(bodies(&s, ana), ["Keep"]);
    assert_eq!(s.member_note_history(ana).unwrap().len(), 1);
    s.delete_member_note(&agent, ana, note).unwrap();
}

#[test]
fn a_limited_connection_has_no_memory_of_another_project() {
    let mut s = setup();
    let other = s.create_member(&Actor::Human, "web", draft("Bo")).unwrap();
    s.restrict("api").unwrap();
    for result in [
        s.member_notes(other).map(|_| ()),
        s.member_note_history(other).map(|_| ()),
        s.add_member_note(&Actor::Agent("claude".into()), other, "x").map(|_| ()),
    ] {
        assert!(matches!(result, Err(Error::Forbidden(_))));
    }
}

/// A member with the CLI `codex` and the model `model`.
fn coder(s: &mut Service, project: &str, name: &str, model: &str) -> i64 {
    let choice = AgentChoice { model: model.into(), ..AgentChoice::of("codex") };
    s.create_member(&Actor::Human, project, MemberDraft { choice, ..draft(name) }).unwrap()
}

/// The choice of a member, as a caller saves it. The core empties the other fields.
fn of_member(id: i64) -> AgentChoice {
    AgentChoice { model: "lost".into(), member: Some(id), ..AgentChoice::of("claude") }
}

fn saved(id: i64) -> AgentChoice {
    AgentChoice { member: Some(id), ..Default::default() }
}

/// A project with a folder, all the rules on and many slots.
fn board(edit: impl FnOnce(&mut Workflow)) -> Service {
    let mut s = setup();
    s.link_repo("api", "path:/nowhere", Some(std::path::Path::new("/"))).unwrap();
    let mut wf = workflow(edit);
    wf.concurrency = Concurrency::Worktree;
    wf.max_parallel = 8;
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    s
}

fn workflow(edit: impl FnOnce(&mut Workflow)) -> Workflow {
    let rule = Rule { enabled: true, mode: Some(config::RunMode::Headless), ..Default::default() };
    let mut wf = Workflow { work: rule.clone(), changes: rule.clone(), review: rule, ..Default::default() };
    edit(&mut wf);
    wf
}

fn card(s: &mut Service, tags: &[&str], member: Option<i64>) -> String {
    let new =
        NewTask { title: "Work".into(), tags: tags.iter().map(|t| t.to_string()).collect(), ..Default::default() };
    let reference = s.create_task(&Actor::Human, "api", new).unwrap().reference;
    if let Some(id) = member {
        let up = TaskUpdate { agent: Some(Some(of_member(id))), ..Default::default() };
        s.update_task(&Actor::Human, &reference, up).unwrap();
    }
    reference
}

fn move_to(s: &mut Service, reference: &str, status: Status) {
    let code = (status == Status::Review).then_some(CodeChange::None);
    s.update_task(&Actor::Human, reference, TaskUpdate { status: Some(status), code, ..Default::default() }).unwrap();
}

fn claim(s: &mut Service, reference: &str) -> Run {
    let found = s.run_candidates("api").unwrap().into_iter().find(|c| c.reference == reference).unwrap();
    s.claim_run(&found, &config::Config::default()).unwrap().unwrap()
}

fn preset(member: i64, model: &str) -> AgentChoice {
    AgentChoice { model: model.into(), member: Some(member), ..AgentChoice::of("codex") }
}

#[test]
fn a_run_has_the_preset_of_the_member_of_each_source() {
    let mut s = board(|_| ());
    let (own, rule, route, reviewer) = (
        coder(&mut s, "api", "Own", "m1"),
        coder(&mut s, "api", "Rule", "m2"),
        coder(&mut s, "api", "Route", "m3"),
        coder(&mut s, "api", "Reviewer", "m4"),
    );
    let wf = workflow(|wf| {
        wf.concurrency = Concurrency::Worktree;
        wf.max_parallel = 8;
        wf.work.choice = of_member(rule);
        wf.review.choice = of_member(reviewer);
        wf.routes = vec![Route { tag: "ui".into(), choice: of_member(route), ..Default::default() }];
    });
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let wf = s.workflow("api").unwrap();
    assert_eq!((wf.work.choice, wf.routes[0].choice.clone()), (saved(rule), saved(route)));

    let with_member = card(&mut s, &["ui"], Some(own));
    let by_rule = card(&mut s, &[], None);
    let by_route = card(&mut s, &["ui"], None);
    let in_review = card(&mut s, &[], Some(own));
    move_to(&mut s, &in_review, Status::Review);
    assert_eq!(s.task(&with_member).unwrap().agent, Some(saved(own)));

    assert_eq!(claim(&mut s, &with_member).choice, preset(own, "m1"));
    assert_eq!(claim(&mut s, &by_rule).choice, preset(rule, "m2"));
    assert_eq!(claim(&mut s, &by_route).choice, preset(route, "m3"));
    // The member of the card does not review.
    assert_eq!(claim(&mut s, &in_review).choice, preset(reviewer, "m4"));
}

#[test]
fn a_change_of_the_preset_reaches_only_the_next_runs() {
    let mut s = board(|_| ());
    let ana = coder(&mut s, "api", "Ana", "old");
    let first = card(&mut s, &[], Some(ana));
    let second = card(&mut s, &[], Some(ana));
    let run = claim(&mut s, &first);
    let choice = AgentChoice::of("claude");
    s.update_member(&Actor::Human, ana, MemberDraft { choice, ..draft("Ana") }).unwrap();
    assert_eq!(claim(&mut s, &second).choice, AgentChoice { member: Some(ana), ..AgentChoice::of("claude") });
    assert_eq!(s.run(run.id).unwrap().choice, preset(ana, "old"));
}

fn schedule(s: &mut Service, action: ScheduleAction) -> Schedule {
    let timing = Timing::Every { hours: 1, start: 0 };
    let draft = ScheduleDraft { name: "Hourly".into(), action, timing, catch_up: false, overlap: false };
    s.save_schedule(&Actor::Human, "api", None, draft, &schedule::local_zone()).unwrap()
}

fn agent_action(id: i64) -> ScheduleAction {
    ScheduleAction::Agent { choice: of_member(id), prompt: "Look".into(), mode: Some(config::RunMode::Headless) }
}

fn card_action(id: i64) -> ScheduleAction {
    ScheduleAction::Card(CardTemplate { title: "Update".into(), choice: of_member(id), ..Default::default() })
}

#[test]
fn a_schedule_starts_with_the_preset_of_the_member() {
    let mut s = board(|_| ());
    let ana = coder(&mut s, "api", "Ana", "m1");
    let agent = schedule(&mut s, agent_action(ana));
    let cards = schedule(&mut s, card_action(ana));
    s.run_schedule_now(&Actor::Human, agent.id).unwrap();
    s.run_schedule_now(&Actor::Human, cards.id).unwrap();
    let reference = s.schedule_runs(cards.id).unwrap()[0].reference.clone().unwrap();
    assert_eq!(s.task(&reference).unwrap().agent, Some(saved(ana)));
    // The run of a card keeps the member and the CLI, also after a new preset.
    let of_card = s.schedule_runs(cards.id).unwrap().remove(0).choice;
    assert_eq!((of_card.member, of_card.agent), (Some(ana), preset(ana, "m1").agent));
    let run = s.claim_schedule_run("api", &config::Config::default()).unwrap().unwrap();
    assert_eq!(run.choice, preset(ana, "m1"));
}

#[test]
fn a_saved_choice_refuses_a_member_that_the_project_cannot_use() {
    let mut s = board(|_| ());
    let other = coder(&mut s, "web", "Web", "m1");
    let old = coder(&mut s, "api", "Old", "m1");
    s.archive_member(&Actor::Human, old).unwrap();
    let reference = card(&mut s, &[], None);
    for (id, part) in [(other, "another project"), (old, "archived"), (old + 9, "does not exist")] {
        let up = TaskUpdate { agent: Some(Some(of_member(id))), ..Default::default() };
        let mut results = vec![s.update_task(&Actor::Human, &reference, up).map(|_| ())];
        for edit in [
            (|wf: &mut Workflow, c| wf.changes.choice = c) as fn(&mut Workflow, AgentChoice),
            |wf, c| wf.extra_reviewers = vec![Reviewer { name: "Two".into(), choice: c, ..Default::default() }],
            |wf, c| wf.routes = vec![Route { tag: "ui".into(), choice: c, ..Default::default() }],
        ] {
            let wf = workflow(|wf| edit(wf, of_member(id)));
            results.push(s.set_workflow(&Actor::Human, "api", wf));
        }
        for action in [agent_action(id), card_action(id)] {
            let timing = Timing::Every { hours: 1, start: 0 };
            let draft = ScheduleDraft { name: "No".into(), action, timing, catch_up: false, overlap: false };
            let zone = schedule::local_zone();
            results.push(s.save_schedule(&Actor::Human, "api", None, draft, &zone).map(|_| ()));
        }
        for result in results {
            let error = result.unwrap_err().to_string();
            assert!(error.contains(part), "{error}");
        }
    }
    let ana = coder(&mut s, "api", "Ana", "m1");
    let wf = workflow(|wf| wf.reserve = of_member(ana));
    let error = s.set_workflow(&Actor::Human, "api", wf).unwrap_err().to_string();
    assert!(error.contains("reserve agent cannot be a member"), "{error}");
}

#[test]
fn the_uses_of_a_member_have_the_cards_with_an_agent_at_work() {
    let mut s = board(|_| ());
    let ana = coder(&mut s, "api", "Ana", "m1");
    let reference = card(&mut s, &[], Some(ana));
    assert!(s.member_uses(ana).unwrap().running.is_empty());
    claim(&mut s, &reference);
    assert_eq!(s.member_uses(ana).unwrap().running, [reference]);
}

#[test]
fn an_archive_removes_all_the_uses_of_the_member() {
    let mut s = board(|_| ());
    let ana = coder(&mut s, "api", "Ana", "m1");
    let bo = coder(&mut s, "api", "Bo", "m2");
    let wf = workflow(|wf| {
        wf.work.choice = of_member(ana);
        wf.changes.choice = of_member(bo);
        wf.extra_reviewers = vec![Reviewer { name: "Two".into(), choice: of_member(ana), ..Default::default() }];
        wf.routes = vec![
            Route { tag: "ui".into(), choice: of_member(bo), ..Default::default() },
            Route { tag: "db".into(), choice: of_member(ana), ..Default::default() },
        ];
    });
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let open = card(&mut s, &[], Some(ana));
    let done = card(&mut s, &[], Some(ana));
    move_to(&mut s, &done, Status::Done);
    let agent = schedule(&mut s, agent_action(ana));
    let cards = schedule(&mut s, card_action(ana));
    s.run_schedule_now(&Actor::Human, agent.id).unwrap();

    let uses = s.member_uses(ana).unwrap();
    assert_eq!(
        uses,
        MemberUses {
            cards: vec![open.clone()],
            running: vec![],
            rules: vec![RuleKind::Work],
            routes: vec![1],
            reviewers: vec!["Two".into()],
            schedules: vec![(agent.id, "Hourly".into()), (cards.id, "Hourly".into())],
        }
    );

    s.archive_member(&Actor::Human, ana).unwrap();
    assert_eq!(s.member_uses(ana).unwrap(), MemberUses::default());
    assert_eq!((s.task(&open).unwrap().agent, s.task(&done).unwrap().agent), (None, None));
    let wf = s.workflow("api").unwrap();
    assert_eq!((wf.work.choice, wf.changes.choice), (AgentChoice::default(), saved(bo)));
    assert_eq!(wf.extra_reviewers[0].choice, AgentChoice::default());
    assert_eq!(wf.routes.iter().map(|r| r.tag.as_str()).collect::<Vec<_>>(), ["ui"]);
    for schedule in s.schedules("api").unwrap() {
        let choice = match schedule.draft.action {
            ScheduleAction::Card(card) => card.choice,
            ScheduleAction::Agent { choice, .. } => choice,
        };
        assert_eq!(choice, AgentChoice::default());
    }
    assert_eq!(s.schedule_runs(agent.id).unwrap()[0].choice, AgentChoice::default());
}

#[test]
fn the_next_card_of_a_plan_does_not_get_an_archived_member() {
    let mut s = board(|_| ());
    let ana = coder(&mut s, "api", "Ana", "m1");
    let plan = s.start_plan(&Actor::Human, "api", "Goal", AgentChoice::of("claude")).unwrap();
    let item = |title: &str| PlanItem { title: title.into(), ..Default::default() };
    let items = [item("a"), item("b")];
    s.propose_plan(&Actor::agent("claude").unwrap(), plan.id, None, &items).unwrap();
    let cards = s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, true).unwrap();
    let (first, second) = (cards[0].reference.clone(), cards[1].reference.clone());
    let up = TaskUpdate { agent: Some(Some(of_member(ana))), ..Default::default() };
    s.update_task(&Actor::Human, &first, up).unwrap();
    let run = claim(&mut s, &first);
    assert_eq!(run.choice, preset(ana, "m1"));
    assert!(s.begin_run(run.id).unwrap());
    move_to(&mut s, &first, Status::Done);
    s.end_run(run.id, "done").unwrap();

    s.archive_member(&Actor::Human, ana).unwrap();
    assert_eq!(claim(&mut s, &second).choice, AgentChoice { member: None, ..preset(ana, "m1") });
}

#[test]
fn an_old_saved_choice_has_no_member() {
    let choice: AgentChoice = serde_json::from_str(r#"{"agent":"claude","model":"opus"}"#).unwrap();
    assert_eq!(choice, AgentChoice { model: "opus".into(), ..AgentChoice::of("claude") });
    assert!(!serde_json::to_string(&choice).unwrap().contains("member"));
}

/// A member with the CLI `claude`, which gets the ID of its conversation at the start.
fn claude(s: &mut Service, name: &str) -> i64 {
    s.create_member(&Actor::Human, "api", draft(name)).unwrap()
}

/// All the rules on, in the folder of the repository.
fn shared_board(s: &mut Service, edit: impl FnOnce(&mut Workflow)) {
    s.link_repo("api", "path:/nowhere", Some(std::path::Path::new("/"))).unwrap();
    s.set_workflow(&Actor::Human, "api", workflow(edit)).unwrap();
}

fn candidate(s: &Service, reference: &str) -> Candidate {
    kartaro_core::dispatch::queue(s, "api", &config::Config::default())
        .unwrap()
        .into_iter()
        .find(|c| c.reference == reference)
        .unwrap()
}

/// Starts the run of the card with its conversation, then ends it. Gives the ID of the conversation that the
/// run uses.
fn work(s: &mut Service, reference: &str) -> i64 {
    let found = candidate(s, reference);
    let run = s.claim_run(&found, &config::Config::default()).unwrap().unwrap_or_else(|| panic!("{found:?}"));
    let owner = SessionOwner::Run(run.id);
    let id = match &found.from {
        Some(kept) => kept.id,
        None => {
            let folder = std::path::Path::new("/");
            let mode = config::RunMode::Kartaro;
            let member = run.choice.member;
            session::prepare(s, owner, &run.choice.agent, "claude {prompt}", mode, folder, false, member).unwrap();
            s.last_session(owner).unwrap().unwrap().id
        }
    };
    s.end_run(run.id, "").unwrap();
    end_conversation(s, id);
    id
}

/// The process of the conversation ends. A file of the CLI keeps its ID.
fn end_conversation(s: &mut Service, id: i64) {
    let Some(open) = s.unfinished_sessions().unwrap().into_iter().find(|o| o.id == id) else { return };
    let dir = std::env::temp_dir().join(format!("kartaro-team-store-{}-{}", std::process::id(), open.session));
    std::fs::create_dir_all(dir.join("-api")).unwrap();
    std::fs::write(dir.join(format!("-api/{}.jsonl", open.session)), "").unwrap();
    let mut stores = session::Stores::from_env();
    stores.claude = dir.clone();
    session::finish(s, &stores, &open, None).unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

fn finish(s: &mut Service, reference: &str) -> i64 {
    let id = work(s, reference);
    move_to(s, reference, Status::Done);
    id
}

fn plan(s: &mut Service, members: &[Option<i64>]) -> Vec<String> {
    let id = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items: Vec<_> =
        (0..members.len()).map(|i| PlanItem { title: format!("card {i}"), ..Default::default() }).collect();
    s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    let tasks = s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    for (task, member) in tasks.iter().zip(members) {
        if let Some(id) = member {
            let up = TaskUpdate { agent: Some(Some(of_member(*id))), ..Default::default() };
            s.update_task(&Actor::Human, &task.reference, up).unwrap();
        }
    }
    tasks.into_iter().map(|t| t.reference).collect()
}

#[test]
fn each_member_continues_its_own_conversation_in_a_plan() {
    let mut s = setup();
    shared_board(&mut s, |_| ());
    let (ana, bo) = (claude(&mut s, "Ana"), claude(&mut s, "Bo"));
    let cards = plan(&mut s, &[Some(ana), Some(bo), Some(ana), Some(bo)]);
    let first = finish(&mut s, &cards[0]);
    let second = finish(&mut s, &cards[1]);
    assert_ne!(first, second);
    assert_eq!(finish(&mut s, &cards[2]), first);
    assert_eq!(finish(&mut s, &cards[3]), second);
}

#[test]
fn the_cards_with_no_member_of_a_plan_do_not_use_the_conversation_of_a_member() {
    let mut s = setup();
    shared_board(&mut s, |_| ());
    let ana = claude(&mut s, "Ana");
    let cards = plan(&mut s, &[Some(ana), None, Some(ana), None]);
    let of_ana = finish(&mut s, &cards[0]);
    assert_eq!(candidate(&s, &cards[1]).choice.member, None);
    let other = finish(&mut s, &cards[1]);
    assert_ne!(of_ana, other);
    assert_eq!(finish(&mut s, &cards[2]), of_ana);
    assert_eq!(finish(&mut s, &cards[3]), other);
}

#[test]
fn a_member_of_the_rule_has_its_own_conversation_in_a_plan() {
    let mut s = setup();
    let ana = claude(&mut s, "Ana");
    shared_board(&mut s, |wf| wf.work.choice = of_member(ana));
    let bo = claude(&mut s, "Bo");
    let cards = plan(&mut s, &[Some(bo), None, None]);
    let of_bo = finish(&mut s, &cards[0]);
    assert_eq!(candidate(&s, &cards[1]).choice.member, Some(ana));
    let of_ana = finish(&mut s, &cards[1]);
    assert_ne!(of_bo, of_ana);
    assert_eq!(finish(&mut s, &cards[2]), of_ana);
}

#[test]
fn the_changes_continue_only_the_conversation_of_the_same_member() {
    let mut s = setup();
    shared_board(&mut s, |_| ());
    let (ana, bo) = (claude(&mut s, "Ana"), claude(&mut s, "Bo"));
    let solo = AgentChoice::of("claude");
    for (first, then, continues) in [
        (of_member(ana), of_member(ana), true),
        (of_member(ana), of_member(bo), false),
        (of_member(ana), solo.clone(), false),
        (solo.clone(), of_member(ana), false),
        (solo.clone(), solo, true),
    ] {
        let reference = card(&mut s, &[], None);
        let up = |choice| TaskUpdate { agent: Some(Some(choice)), ..Default::default() };
        s.update_task(&Actor::Human, &reference, up(first)).unwrap();
        let id = work(&mut s, &reference);
        move_to(&mut s, &reference, Status::Review);
        s.update_task(&Actor::Human, &reference, up(then.clone())).unwrap();
        move_to(&mut s, &reference, Status::Todo);
        let found = candidate(&s, &reference);
        assert_eq!(found.rule, RuleKind::Changes);
        assert_eq!(found.from.map(|s| s.id), continues.then_some(id), "{then:?}");
        move_to(&mut s, &reference, Status::Done);
    }
}

/// A database in a new folder, with the usage limit of the CLI `codex`.
fn limited_board(name: &str) -> (Service, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("kartaro-team-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    shared_board(&mut s, |wf| wf.reserve = AgentChoice::of("claude"));
    let conn = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    let until = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 3600;
    conn.execute("INSERT INTO agent_limits (agent, until) VALUES ('codex', ?1)", [until as i64]).unwrap();
    (s, dir)
}

#[test]
fn all_the_members_have_the_archived_ones_of_all_projects() {
    let mut s = setup();
    let ana = s.create_member(&Actor::Human, "api", draft("Ana")).unwrap();
    s.create_member(&Actor::Human, "web", draft("Bo")).unwrap();
    s.archive_member(&Actor::Human, ana).unwrap();
    assert_eq!(names(&s.all_members().unwrap()), ["Ana", "Bo"]);
    s.restrict("api").unwrap();
    assert_eq!(names(&s.all_members().unwrap()), ["Ana"]);
}

#[test]
fn a_member_that_works_and_reviews_can_review_its_own_work() {
    let member = |id| AgentChoice { member: Some(id), ..Default::default() };
    let mut wf = Workflow::default();
    wf.work.choice = member(1);
    wf.routes = vec![
        Route { tag: "a".into(), choice: member(2), ..Default::default() },
        Route { tag: "b".into(), choice: member(1), ..Default::default() },
    ];
    wf.review.choice = member(1);
    wf.extra_reviewers = vec![
        Reviewer { id: 1, choice: member(2), ..Default::default() },
        Reviewer { id: 2, choice: member(3), ..Default::default() },
    ];
    // With no review, no member reviews.
    assert_eq!(wf.self_reviewers(), Vec::<i64>::new());
    assert!(!wf.reviews(1));
    wf.review.enabled = true;
    assert_eq!(wf.self_reviewers(), [1, 2]);
    // A member that only reviews is a reviewer, but it has no own work.
    assert!(wf.reviews(3) && !wf.reviews(4));
}

#[test]
fn the_reserve_agent_keeps_the_member() {
    let (mut s, dir) = limited_board("reserve");
    let ana = coder(&mut s, "api", "Ana", "m1");
    let reserve = AgentChoice { member: Some(ana), ..AgentChoice::of("claude") };

    // A new run, and a run that waits.
    let new = card(&mut s, &[], Some(ana));
    let start = |s: &mut Service, reference: &str| {
        let found = candidate(s, reference);
        s.claim_run(&found, &config::Config::default()).unwrap().unwrap_or_else(|| panic!("{found:?}"))
    };
    let run = start(&mut s, &new);
    assert_eq!(run.choice, reserve);
    s.end_run(run.id, "").unwrap();
    let queued = card(&mut s, &[], Some(ana));
    s.send_to_agent(&Actor::Human, &queued, RuleKind::Work, &config::Config::default()).unwrap();
    let run = start(&mut s, &queued);
    assert_eq!(run.choice, reserve);
    s.end_run(run.id, "").unwrap();

    let schedule = schedule(&mut s, agent_action(ana));
    s.run_schedule_now(&Actor::Human, schedule.id).unwrap();
    let run = s.claim_schedule_run("api", &config::Config::default()).unwrap().unwrap();
    assert_eq!(run.choice, reserve);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_reserve_agent_of_a_member_comes_before_the_one_of_the_project() {
    let (mut s, dir) = limited_board("member-reserve");
    let ana = coder(&mut s, "api", "Ana", "m1");
    let own = AgentChoice { model: "m2".into(), ..AgentChoice::of("gemini") };
    let with = |reserve: AgentChoice| MemberDraft {
        choice: AgentChoice { model: "m1".into(), ..AgentChoice::of("codex") },
        reserve,
        ..draft("Ana")
    };
    s.update_member(&Actor::Human, ana, with(AgentChoice { model: " m2 ".into(), ..own.clone() })).unwrap();
    assert_eq!(s.member(ana).unwrap().reserve, own);
    let first = AgentChoice { member: Some(ana), ..own };
    let second = AgentChoice { member: Some(ana), ..AgentChoice::of("claude") };

    // A new card uses the agent of the member.
    let config = config::Config::default();
    let reference = card(&mut s, &[], Some(ana));
    let run = s.claim_run(&candidate(&s, &reference), &config).unwrap().unwrap();
    assert_eq!(run.choice, first);

    // The agent of the member is at its limit too: the same run continues with the one of the project.
    let conn = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    let until = kartaro_core::now() + 3600;
    let limit = "INSERT INTO agent_limits (agent, until) VALUES ('gemini m2', ?1)";
    conn.execute(limit, [until]).unwrap();
    conn.execute("UPDATE runs SET state = 'queued', resume_at = ?1 WHERE id = ?2", [until, run.id]).unwrap();
    let next = s.claim_run(&candidate(&s, &reference), &config).unwrap().unwrap();
    assert_eq!((next.id, next.choice), (run.id, second.clone()));
    s.end_run(run.id, "").unwrap();

    // The schedules have the same order.
    let schedule = schedule(&mut s, agent_action(ana));
    s.run_schedule_now(&Actor::Human, schedule.id).unwrap();
    let planned = s.claim_schedule_run("api", &config).unwrap().unwrap();
    assert_eq!(planned.choice, second);
    s.end_schedule_run(planned.id, None).unwrap();
    conn.execute("DELETE FROM agent_limits WHERE agent = 'gemini m2'", []).unwrap();
    s.run_schedule_now(&Actor::Human, schedule.id).unwrap();
    let planned = s.claim_schedule_run("api", &config).unwrap().unwrap();
    assert_eq!(planned.choice, first);

    // A member is not a reserve agent, and a model alone is no agent.
    let error = s.update_member(&Actor::Human, ana, with(of_member(ana))).unwrap_err().to_string();
    assert!(error.contains("reserve agent cannot be a member"), "{error}");
    s.update_member(&Actor::Human, ana, with(AgentChoice { model: "m2".into(), ..Default::default() })).unwrap();
    assert_eq!(s.member(ana).unwrap().reserve, AgentChoice::default());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The references of the cards of `query` in all the columns.
fn found(s: &Service, query: &str) -> Vec<String> {
    let mut refs: Vec<_> = s.list_tasks(None, query, None).unwrap().into_iter().map(|t| t.reference).collect();
    refs.sort();
    refs
}

/// The conversation of "Run agent" of a member on a card.
fn run_agent(s: &mut Service, reference: &str, member: i64) {
    let owner = SessionOwner::Task(s.task(reference).unwrap().id);
    let (mode, folder) = (config::RunMode::Kartaro, std::path::Path::new("/"));
    session::prepare(s, owner, "claude", "claude {prompt}", mode, folder, false, Some(member)).unwrap();
}

#[test]
fn the_filter_member_finds_the_assigned_cards_and_the_conversations() {
    let mut s = setup();
    let (ana, bo) = (claude(&mut s, "Ana"), claude(&mut s, "Bo"));
    let assigned = card(&mut s, &[], Some(ana));
    let talked = card(&mut s, &[], None);
    run_agent(&mut s, &talked, ana);
    let both = card(&mut s, &[], Some(ana));
    run_agent(&mut s, &both, bo);
    let done = card(&mut s, &[], Some(bo));
    move_to(&mut s, &done, Status::Done);
    let free = card(&mut s, &[], None);

    assert_eq!(found(&s, "member:Ana"), [assigned.clone(), talked.clone(), both.clone()]);
    assert_eq!(found(&s, "member:Bo"), [both.clone(), done.clone()]);
    assert_eq!(found(&s, "-member:Ana"), [done.clone(), free]);
    assert_eq!(found(&s, "member:Ana OR member:Bo"), [assigned, talked, both, done]);
    assert!(found(&s, "member:Nobody").is_empty());
    assert_eq!(found(&s, "-member:Nobody").len(), 5);
    // The name is exact, as with `owner:`.
    assert!(found(&s, "member:ana").is_empty());
}

#[test]
fn the_filter_member_finds_the_finished_and_queued_runs_but_not_the_workflow_alone() {
    let mut s = board(|_| ());
    let ana = coder(&mut s, "api", "Ana Maria", "m1");
    let wf = workflow(|wf| {
        wf.concurrency = Concurrency::Worktree;
        wf.max_parallel = 8;
        wf.work.choice = of_member(ana);
    });
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let query = r#"member:"Ana Maria""#;
    let finished = card(&mut s, &[], None);
    let queued = card(&mut s, &[], None);
    assert!(found(&s, query).is_empty());

    let run = claim(&mut s, &finished);
    s.end_run(run.id, "exit 0").unwrap();
    let run = claim(&mut s, &queued);
    move_to(&mut s, &queued, Status::AwaitingHuman);
    s.end_run(run.id, "exit 0").unwrap();
    move_to(&mut s, &queued, Status::Doing);
    s.settle_runs(|_| false).unwrap();
    assert_eq!(s.run(run.id).unwrap().state, RunState::Queued);
    // The member is on the runs only, not on the cards.
    assert_eq!(s.task(&queued).unwrap().agent, None);
    assert_eq!(found(&s, query), [finished.clone(), queued.clone()]);

    s.archive_member(&Actor::Human, ana).unwrap();
    assert_eq!(found(&s, query), [finished, queued]);
}

#[test]
fn the_filter_member_finds_the_reviewer_one_time_for_many_runs() {
    let mut s = board(|_| ());
    let ana = coder(&mut s, "api", "Ana", "m1");
    let wf = workflow(|wf| {
        wf.concurrency = Concurrency::Worktree;
        wf.max_parallel = 8;
        wf.review.choice = of_member(ana);
    });
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let reviewed = card(&mut s, &[], None);
    for _ in 0..2 {
        move_to(&mut s, &reviewed, Status::Review);
        let run = claim(&mut s, &reviewed);
        assert_eq!(run.choice.member, Some(ana));
        s.end_run(run.id, "exit 0").unwrap();
        move_to(&mut s, &reviewed, Status::Backlog);
    }
    assert_eq!(found(&s, "member:Ana"), [reviewed]);
}

fn owners(works: &[MemberWork]) -> Vec<WorkOwner> {
    works.iter().map(|w| w.owner.clone()).collect()
}

#[test]
fn the_work_of_a_member_has_each_run_and_conversation_one_time() {
    let mut s = board(|wf| wf.work.enabled = true);
    let (ana, bo) = (claude(&mut s, "Ana"), claude(&mut s, "Bo"));
    assert_eq!(s.member_work(ana, 20).unwrap(), MemberWorks::default());

    // The run has a conversation too, but it is one work.
    let done = card(&mut s, &[], Some(ana));
    work(&mut s, &done);
    move_to(&mut s, &done, Status::Done);
    let talked = card(&mut s, &[], Some(bo));
    run_agent(&mut s, &talked, ana);
    let plan = s.start_plan(&Actor::Human, "api", "the goal", of_member(ana)).unwrap().id;
    let (mode, folder) = (config::RunMode::Kartaro, std::path::Path::new("/"));
    session::prepare(&mut s, SessionOwner::Plan(plan), "claude", "claude {prompt}", mode, folder, false, Some(ana))
        .unwrap();
    // A schedule that makes a card is not a work of the member. The start of an agent is.
    let makes_card = schedule(&mut s, card_action(ana));
    s.run_schedule_now(&Actor::Human, makes_card.id).unwrap();
    let starts = schedule(&mut s, agent_action(ana));
    s.run_schedule_now(&Actor::Human, starts.id).unwrap();

    let works = s.member_work(ana, 20).unwrap();
    let mut current = owners(&works.current);
    current.sort_by_key(|o| format!("{o:?}"));
    assert_eq!(current, [WorkOwner::Plan(plan), WorkOwner::Schedule(starts.id), WorkOwner::Task(talked)]);
    assert_eq!(owners(&works.recent), [WorkOwner::Run(done, RuleKind::Work)]);
    assert!(works.recent[0].ended_at.is_some());
    assert!(works.current.iter().any(|w| w.title == "the goal"));
    assert!(s.member_work(ana, 0).unwrap().recent.is_empty());
    assert_eq!(s.member_work(bo, 20).unwrap(), MemberWorks::default());

    // An archived member keeps its work.
    s.archive_member(&Actor::Human, ana).unwrap();
    assert_eq!(s.member_work(ana, 20).unwrap().recent.len(), 1);
    assert!(matches!(s.member_work(999, 20), Err(Error::NotFound(_))));
}

/// A board in a file, so that a test can write the rows that only an agent makes.
fn board_file(name: &str) -> (Service, rusqlite::Connection, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("kartaro-team-work-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    let conn = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    (s, conn, dir)
}

#[test]
fn a_conversation_that_waits_for_a_message_is_not_current_work() {
    let (mut s, conn, dir) = board_file("chat");
    let ana = claude(&mut s, "Ana");
    let chat = |turn: &str, closed: bool| {
        conn.execute(
            "INSERT INTO agent_sessions (project_id, kind, agent, session, folder, title, acp, turn, created_at, \
             started_at, member_id, closed) VALUES (1, 'chat', 'claude', '', '/', ?1, 1, ?1, 5, 5, ?2, ?3)",
            (turn, ana, closed),
        )
        .unwrap();
        WorkOwner::Chat(conn.last_insert_rowid())
    };
    let (working, idle) = (chat("working", false), chat("idle", false));
    // The human deleted this one.
    chat("idle", true);
    let works = s.member_work(ana, 20).unwrap();
    assert_eq!((owners(&works.current), owners(&works.recent)), (vec![working], vec![idle]));
    assert_eq!(works.recent[0].ended_at, None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_cost_and_the_quality_belong_to_the_member() {
    let (mut s, conn, dir) = board_file("cost");
    let (ana, bo) = (claude(&mut s, "Ana"), claude(&mut s, "Bo"));
    let reference = card(&mut s, &[], None);
    let task = s.task(&reference).unwrap().id;
    let ran = |member: Option<i64>, model: &str, rule: &str, at: i64, cost: f64| {
        conn.execute(
            "INSERT INTO runs (task_id, rule, entry, agent, model, mode, prompt, state, created_at, started_at, \
             member_id) VALUES (?1, ?2, 0, 'claude', ?3, 'headless', '', 'done', ?4, ?4, ?5)",
            (task, rule, model, at, member),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_sessions (project_id, kind, run_id, agent, session, folder, created_at, started_at, \
             ended_at, work_secs, cost, member_id) VALUES (1, 'run', ?1, 'claude', '', '/', ?2, ?2, ?2, 60, ?3, ?4)",
            (conn.last_insert_rowid(), at, cost, member),
        )
        .unwrap();
    };
    // Two models of Ana on one card, a review of Bo, and a run with no member.
    ran(None, "", "work", 10, 8.);
    ran(Some(ana), "opus", "work", 10, 1.);
    ran(Some(ana), "sonnet", "changes", 20, 2.);
    ran(Some(bo), "", "review", 30, 4.);
    move_to(&mut s, &reference, Status::Review);
    move_to(&mut s, &reference, Status::Done);

    let costs = s.member_costs("api", None).unwrap();
    assert_eq!((costs.len(), costs[&ana].cost, costs[&bo].cost), (2, Some(3.), Some(4.)));
    assert_eq!(s.member_costs("api", Some(20)).unwrap()[&ana].cost, Some(2.));

    let quality = s.member_quality("api", None).unwrap();
    assert_eq!(quality.len(), 2);
    let (a, b) = (&quality[&ana], &quality[&bo]);
    assert_eq!((a.cards, a.approved, a.first_try, a.reviewed), (1, 1, 1, 0));
    assert_eq!((b.cards, b.approved, b.reviewed), (1, 0, 1));
    assert_eq!(a.card_cost().unwrap(), "$3.00 per card");
    assert!(s.member_quality("api", Some(now() + 60)).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_notes_have_a_count_for_each_member() {
    let (mut s, ana, bo, _) = two_members();
    s.add_member_note(&Actor::Human, ana, "one").unwrap();
    s.add_member_note(&Actor::Human, ana, "two").unwrap();
    let counts = s.member_note_counts("api").unwrap();
    assert_eq!((counts.get(&ana), counts.get(&bo)), (Some(&2), None));
    assert!(s.member_note_counts("web").unwrap().is_empty());
}
