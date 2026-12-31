use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};
use gpui_component::Root;
use kartaro_core::config::{AgentCommands, Config};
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
    click(cx, "coordinator-start");
    assert!(on(cx));
    app.read_with(cx, |app, _| {
        assert_eq!(app.svc.workflow("api").unwrap().day_cost_cents, 500);
        assert!(app.svc.coordinator_missing("api").unwrap().is_empty());
        assert!(app.coordinator.start.is_none(), "the dialog is closed");
        assert!(app.waits_for_coordinator(), "the page waits for the conversation");
    });

    click(cx, "coordinator-tab-2");
    app.read_with(cx, |app, _| assert!(app.coordinator.tab == CoordinatorTab::Decisions));
    click(cx, "coordinator-new");
    app.read_with(cx, |app, _| assert!(app.svc.coordinator_status("api").unwrap().unwrap().starting));
    click(cx, "coordinator-off");
    assert!(!on(cx));
    std::fs::remove_dir_all(&dir).unwrap();
}
