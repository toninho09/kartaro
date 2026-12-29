use std::cell::Cell;
use std::rc::Rc;

use gpui::{Entity, TestAppContext, VisualTestContext, WeakEntity};
use gpui_component::input::{InputEvent, TextareaState};
use kartaro_core::{AgentSession, SessionOwner};
use serde_json::json;

use super::*;

fn commands(names: &[&str]) -> Vec<Command> {
    names.iter().map(|n| Command { name: (*n).into(), ..Command::default() }).collect()
}

#[test]
fn names_that_start_with_the_word_come_first() {
    let list = commands(&["review", "pr-review", "Release", "compact"]);
    let labels = |word| matches(&list, word).into_iter().map(|i| i.label).collect::<Vec<_>>();
    assert_eq!(labels("RE"), ["/review", "/Release", "/pr-review"]);
    assert_eq!(labels(""), ["/review", "/pr-review", "/Release", "/compact"]);
    assert!(labels("none").is_empty());
}

#[test]
fn the_menu_is_only_for_the_first_word_of_a_command() {
    assert_eq!(command_word("/", 1), Some(""));
    assert_eq!(command_word("/com", 4), Some("com"));
    assert_eq!(command_word("/com now", 2), Some("com"));
    assert_eq!(command_word("/com now", 5), None);
    assert_eq!(command_word("/com\nnow", 6), None);
    assert_eq!(command_word("say /com", 8), None);
    assert_eq!(command_word("", 0), None);
}

/// A conversation in a window, with the focus in its field and the count of the sent messages.
pub(in crate::app::conversation) fn talk(
    cx: &mut TestAppContext,
) -> (Entity<Conversation>, Entity<TextareaState>, Rc<Cell<usize>>, &mut VisualTestContext) {
    cx.update(gpui_component::init);
    let session = AgentSession {
        member: None,
        id: 0,
        owner: SessionOwner::Chat(0),
        project: "api".into(),
        title: String::new(),
        agent: "fake".into(),
        session: String::new(),
        folder: Default::default(),
        branch: None,
        created_at: 0,
        started_at: 0,
        running: true,
        acp: true,
        turn: "idle".into(),
        unread: false,
        pinned: false,
    };
    let (talk, cx) = cx.add_window_view(|_, cx| Conversation::new(1, session, WeakEntity::new_invalid(), cx));
    cx.run_until_parked();
    let input = talk.read_with(cx, |t, _| t.input.clone()).unwrap();
    let sent = Rc::new(Cell::new(0));
    let count = sent.clone();
    cx.update(|window, cx| {
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.subscribe(&input, move |_, event: &InputEvent, _| {
            if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                count.set(count.get() + 1);
            }
        })
        .detach();
    });
    let list = json!([{"name": "compact", "description": "d"}, {"name": "cost", "description": "d"}]);
    let event =
        json!({"kind": "update", "update": {"sessionUpdate": "available_commands_update", "availableCommands": list}});
    talk.update(cx, |t, cx| t.add(&[event], cx));
    cx.run_until_parked();
    (talk, input, sent, cx)
}

#[gpui::test]
fn enter_chooses_with_the_menu_open_and_sends_with_it_closed(cx: &mut TestAppContext) {
    let (_, input, sent, cx) = talk(cx);
    let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.value().to_string());
    cx.simulate_input("/co");
    cx.simulate_keystrokes("down enter");
    assert_eq!((text(cx).as_str(), sent.get()), ("/cost ", 0));
    // The cursor left the first word, so the menu is closed.
    cx.simulate_keystrokes("enter");
    assert_eq!(sent.get(), 1);
}

#[gpui::test]
fn tab_chooses_and_escape_closes_until_the_text_changes(cx: &mut TestAppContext) {
    let (talk, input, sent, cx) = talk(cx);
    let open = |cx: &mut VisualTestContext| talk.read_with(cx, |t, cx| !t.menu_items(cx).is_empty());
    cx.simulate_input("/c");
    assert!(open(cx));
    cx.simulate_keystrokes("escape");
    assert!(!open(cx));
    cx.simulate_keystrokes("enter");
    assert_eq!(sent.get(), 1);
    // The app clears the field when it sends. This test has no app.
    cx.update(|window, cx| input.update(cx, |i, cx| i.set_value("", window, cx)));
    cx.simulate_input("/co");
    assert!(open(cx));
    cx.simulate_keystrokes("tab");
    assert_eq!(input.read_with(cx, |i, _| i.value().to_string()), "/compact ");
    assert!(!open(cx));
}

#[gpui::test]
fn a_choice_keeps_the_lines_after_the_first_word(cx: &mut TestAppContext) {
    let (_, input, _, cx) = talk(cx);
    cx.update(|window, cx| {
        input.update(cx, |i, cx| {
            i.replace_all("/co\nfix the test", window, cx);
            i.set_selected_range(3..3, cx);
        })
    });
    cx.simulate_keystrokes("tab");
    assert_eq!(input.read_with(cx, |i, _| (i.value().to_string(), i.cursor())), ("/compact \nfix the test".into(), 9));
}
