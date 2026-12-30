//! The menus of a card: status, priority and the context menu.
//! Doc: docs/gui/input.md

use super::*;
use kartaro_core::RuleKind;

/// A menu button for the status. `on_pick` runs with the selected status.
pub(super) fn status_menu(current: Status, on_pick: OnPick<Status>, cx: &mut Context<KartaroApp>) -> AnyElement {
    let weak = cx.entity().downgrade();
    Button::new("status")
        .child(
            h_flex()
                .gap_2()
                .child(theme::status_icon(current, cx).xsmall())
                .child(current.label())
                .child(Icon::new(IconName::ChevronDown).xsmall()),
        )
        .ghost()
        .small()
        .dropdown_menu(move |mut menu, _, _| {
            for s in Status::ALL {
                let weak = weak.clone();
                let item = PopupMenuItem::new(s.label()).icon(status_menu_icon(s)).checked(s == current);
                menu = menu.item(item.on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| on_pick(this, s, cx));
                }));
            }
            menu
        })
        .into_any_element()
}

/// A menu button for the priority: None or P0–P3. `on_pick` runs with the selected priority.
pub(in crate::app) fn priority_menu(
    current: Option<u8>,
    on_pick: OnPick<Option<u8>>,
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let weak = cx.entity().downgrade();
    let label = |p: Option<u8>| p.map_or("None".to_string(), |p| format!("P{p}"));
    Button::new("priority")
        .child(
            h_flex()
                .gap_2()
                .children(current.map(|p| priority_bars(p, cx)))
                .child(
                    div()
                        .when(current.is_some(), |d| {
                            d.text_color(theme::text_color(theme::priority_color(current, cx), cx))
                        })
                        .font_weight(FontWeight::MEDIUM)
                        .child(label(current)),
                )
                .child(Icon::new(IconName::ChevronDown).xsmall()),
        )
        .ghost()
        .small()
        .dropdown_menu(move |mut menu, _, _| {
            for p in [None, Some(0u8), Some(1), Some(2), Some(3)] {
                let weak = weak.clone();
                menu = menu.item(PopupMenuItem::new(label(p)).checked(p == current).on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| on_pick(this, p, cx));
                }));
            }
            menu
        })
        .into_any_element()
}

/// The icon of a status in a menu. A menu item draws its icon in the text color, thus it has no status color.
fn status_menu_icon(status: Status) -> Icon {
    Icon::new(theme::status_icon_name(status))
}

/// The items of a card menu: "Copy reference", "Copy as Markdown", "Open in floating window",
/// "Send to author" or "Send to reviewer", "Run agent" and "Copy prompt for" (G-38, G-46, G-145).
/// The task dialog and the card context menu share it (G-63).
pub(in crate::app) fn fill_task_menu(
    mut menu: PopupMenu,
    reference: String,
    runnable: bool,
    app: WeakEntity<KartaroApp>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let prompts = app.upgrade().map(|a| a.read(cx).task_prompts(&reference)).unwrap_or_default();
    let copy_app = app.clone();
    let copy_ref = reference.clone();
    menu = menu.item(PopupMenuItem::new("Copy reference").on_click(move |_, _, cx| {
        let copy_ref = copy_ref.clone();
        let _ = copy_app.update(cx, |this, cx| this.copy_text(&copy_ref, cx));
    }));
    let markdown_app = app.clone();
    let markdown_ref = reference.clone();
    menu = menu.item(PopupMenuItem::new("Copy as Markdown").on_click(move |_, _, cx| {
        let markdown_ref = markdown_ref.clone();
        let _ = markdown_app.update(cx, |this, cx| this.copy_markdown_of(&markdown_ref, cx));
    }));
    let float_app = app.clone();
    let float_ref = reference.clone();
    menu = menu.item(PopupMenuItem::new("Open in floating window").on_click(move |_, _, cx| {
        let float_ref = float_ref.clone();
        let _ = float_app.update(cx, |this, cx| this.open_floating(&float_ref, cx));
    }));
    // The `Service` gives the rule that the card can go to again, if there is one (G-145).
    let send = app.upgrade().and_then(|a| {
        let a = a.read(cx);
        let rule = a.svc.send_rule(&reference).or_log("read.send_rule").flatten()?;
        let active = a.board_runs.values().any(|r| r.reference == reference && r.state.active());
        Some((rule, active))
    });
    if let Some((rule, active)) = send {
        let label = match rule {
            RuleKind::Review => "Send to reviewer",
            RuleKind::Work | RuleKind::Changes => "Send to author",
        };
        let (send_app, send_ref) = (app.clone(), reference.clone());
        menu = menu.item(PopupMenuItem::new(label).disabled(active).on_click(move |_, _, cx| {
            let _ = send_app.update(cx, |this, cx| this.send_to_agent(&send_ref, rule, cx));
        }));
    }
    // "Run agent" (G-86, G-89): one submenu for each CLI, with one item for each mode.
    // The items are disabled for human-only and finished tasks.
    let run_app = app.clone();
    let agents = app.upgrade().map(|a| {
        let config = &a.read(cx).config;
        config.run_agents().into_iter().map(|(bin, name)| (run_modes(config, &bin), bin, name)).collect::<Vec<_>>()
    });
    let mut agents = agents.unwrap_or_default();
    // The member of the card comes first: its CLI runs as the member (P-133).
    let member = app.upgrade().and_then(|a| {
        let a = a.read(cx);
        let id = a.svc.task(&reference).or_log("read.task").and_then(|t| t.agent?.member)?;
        let member = a.svc.member(id).or_log("read.member")?;
        let bin = member.choice.agent;
        a.config.run_agents().iter().any(|(own, _)| *own == bin).then_some((bin, member.name))
    });
    if let Some((bin, name)) = member {
        let modes = app.upgrade().map(|a| run_modes(&a.read(cx).config, &bin)).unwrap_or_default();
        agents.insert(0, (modes, bin, name));
    }
    let run_ref = reference;
    // Without a CLI or for a card that cannot run, an item tells why (G-d20261230-10).
    let blocked = app.upgrade().filter(|_| !runnable).and_then(|a| a.read(cx).svc.task(&run_ref).or_log("read.task"));
    if let Some(task) = blocked {
        let why = if task.human { "the card is for humans only" } else { "the card is finished" };
        menu = menu.item(PopupMenuItem::new(format!("Run agent: {why}")).disabled(true));
    } else if agents.is_empty() {
        let connect_app = app.clone();
        menu = menu.item(PopupMenuItem::new("Connect an agent…").on_click(move |_, _, cx| {
            let _ = connect_app.update(cx, |this, cx| {
                this.in_main(cx, |app, window, cx| app.open_settings_agents(window, cx));
            });
        }));
    } else {
        menu = menu.submenu("Run agent", window, cx, move |mut menu, window, cx| {
            for (modes, bin, name) in &agents {
                let (run_app, run_ref, bin) = (run_app.clone(), run_ref.clone(), bin.clone());
                let modes = modes.clone();
                menu = menu.submenu(name.clone(), window, cx, move |mut menu, _, _| {
                    for mode in modes.clone() {
                        let (run_app, run_ref, bin) = (run_app.clone(), run_ref.clone(), bin.clone());
                        let item = PopupMenuItem::new(mode_label(mode));
                        menu = menu.item(item.on_click(move |_, window, cx| {
                            let _ = run_app.update(cx, |this, cx| {
                                this.run_agent(RunTarget::Task(&run_ref), &bin, mode, window, cx)
                            });
                        }));
                    }
                    menu
                });
            }
            menu
        });
    }
    if !prompts.is_empty() {
        menu = menu.submenu("Copy prompt for", window, cx, move |mut menu, _, _| {
            for (agent, text) in prompts.clone() {
                let send_app = app.clone();
                let click_agent = agent.clone();
                menu = menu.item(PopupMenuItem::new(agent).on_click(move |_, _, cx| {
                    let click_agent = click_agent.clone();
                    let text = text.clone();
                    let _ = send_app.update(cx, |this, cx| this.copy_agent_prompt(&click_agent, &text, cx));
                }));
            }
            menu
        });
    }
    menu
}
