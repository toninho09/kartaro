use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};
use gpui_component::Root;
use kartaro_core::config::{AgentCommands, AgentDefaults, Config};
use kartaro_core::dispatch::Dispatcher;
use kartaro_core::{AgentChoice, AutonomySetup, Service};

use super::*;

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id} on the screen"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

/// A board with the linked project `api`. The command of the agent is `true`, so no real CLI starts.
fn board(dir: &Path) -> (Service, Config) {
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let user = ["-c", "user.name=a", "-c", "user.email=a@b.c"];
    for args in [&["init", "-q"][..], &["commit", "-q", "--allow-empty", "-m", "a"]] {
        assert!(Command::new("git").arg("-C").arg(&repo).args(user).args(args).status().unwrap().success());
    }
    let fake = AgentCommands { terminal: "true".into(), headless: "true".into(), acp: "true".into() };
    let config = Config { agent_commands: [("claude".to_string(), fake)].into(), ..Default::default() };
    kartaro_core::config::save(dir, &config).unwrap();
    let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
    let remote = format!("path:{}", repo.display());
    svc.create_project_with("api", "API", Some((&remote, Some(&repo))), &AutonomySetup::default()).unwrap();
    (svc, config)
}

#[gpui::test]
fn the_clicks_turn_the_mode_on_and_off(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("kartaro-gui-coordinator-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (svc, config) = board(&dir);
    cx.update(gpui_component::init);
    let made = Rc::new(RefCell::new(None));
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| KartaroApp::new(svc, Ok(config), crate::RunOptions::default(), None, window, cx));
        *made.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = made.borrow_mut().take().unwrap();
    cx.simulate_resize(size(px(1400.), px(1000.)));
    let on = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.svc.project("api").unwrap().coordinator.on);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_coordinator_start("api", window, cx);
            app.coordinator.start.as_mut().unwrap().settings.agent = AgentChoice::of("claude");
            app.coordinator.cost.update(cx, |input, cx| input.set_value("5", window, cx));
        })
    });
    cx.run_until_parked();
    assert!(!on(cx));

    // The row gets the default model of the field, and the same model can have a second effort.
    app.update(cx, |app, cx| {
        let defaults = AgentDefaults { model: "sonnet".into(), effort: "low".into(), ..Default::default() };
        app.config.agent_defaults.insert("claude".into(), defaults);
        app.coordinator.start.as_mut().unwrap().settings.models.clear();
        app.coordinator.model.update(cx, |p, _| p.choice = AgentChoice::of("claude"));
    });
    click(cx, "coordinator-model-add");
    app.update(cx, |app, cx| app.coordinator.model.update(cx, |p, _| p.choice.effort = "high".into()));
    click(cx, "coordinator-model-add");
    click(cx, "coordinator-model-add");
    app.read_with(cx, |app, _| {
        let models = &app.coordinator.start.as_ref().unwrap().settings.models;
        let rows: Vec<_> = models.iter().map(|m| m.text()).collect();
        assert_eq!(rows, ["claude sonnet (effort low)", "claude sonnet (effort high)"]);
    });

    app.update(cx, |app, cx| {
        assert!(app.change_coordinator(|s| s.keep_conversation = true, cx));
    });
    app.update(cx, |app, _| app.svc.set_paused(&Actor::Human, "api", true).unwrap());
    click(cx, "coordinator-start");
    app.read_with(cx, |app, _| assert!(!app.svc.project("api").unwrap().paused));
    assert!(on(cx));
    app.read_with(cx, |app, _| {
        assert!(app.svc.project("api").unwrap().coordinator.keep_conversation);
        assert_eq!(app.svc.workflow("api").unwrap().day_cost_cents, 500);
        assert!(app.svc.coordinator_missing("api").unwrap().is_empty());
        assert!(app.coordinator.start.is_none(), "the dialog is closed");
        assert!(app.waits_for_coordinator(), "the page waits for the conversation");
    });

    // The agent `true` ends at once: the first conversation fails, and the coordinator waits.
    app.update(cx, |app, _| {
        let mut dispatcher = Dispatcher::new(dir.clone(), "true".into(), false, None);
        dispatcher.tick(&mut app.svc, &app.config);
        let chat = app.svc.coordinator_chat("api").unwrap().unwrap();
        kartaro_core::dispatch::exec_talk(&mut app.svc, &dir, chat).unwrap();
        assert!(app.svc.coordinator_status("api").unwrap().unwrap().retry_at.is_some());
        app.reload_coordinator();
        // An event that the coordinator did not get.
        app.coordinator.status.as_mut().unwrap().pending = vec!["api#1 asks a question.".into()];
    });
    app.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    app.read_with(cx, |app, _| assert_eq!(app.coordinator_pending(), 1));
    assert!(cx.debug_bounds("coordinator-pending").is_some());
    click(cx, "coordinator-again");
    app.read_with(cx, |app, _| {
        let status = app.svc.coordinator_status("api").unwrap().unwrap();
        assert!(status.retry_at.is_none() && !status.stopped && !status.starting);
    });

    click(cx, "coordinator-tab-2");
    app.read_with(cx, |app, _| assert!(app.coordinator.tab == CoordinatorTab::Decisions));
    click(cx, "coordinator-new");
    app.read_with(cx, |app, _| assert!(app.svc.coordinator_status("api").unwrap().unwrap().starting));
    app.update(cx, |app, cx| app.write(cx, |svc| svc.set_paused(&Actor::Human, "api", true)));
    cx.run_until_parked();
    click(cx, "coordinator-resume");
    app.read_with(cx, |app, _| assert!(!app.svc.project("api").unwrap().paused));
    click(cx, "coordinator-off");
    assert!(!on(cx));
    std::fs::remove_dir_all(&dir).unwrap();
}
