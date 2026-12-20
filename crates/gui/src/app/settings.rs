//! The body of the "Settings" dialog: appearance, the waiting statuses and the settings of the current project.

use std::path::PathBuf;
use std::process::Command;

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Window, div, px};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonGroup, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable, h_flex, v_flex};
use kartaro_core::config::ThemeChoice;
use kartaro_core::connect::{self, ConnectState, ConnectTarget};
use kartaro_core::{Actor, Status};

use super::{KartaroApp, section_label};
use crate::theme;

/// One row of Settings → Agents (G-40).
pub(super) struct AgentRow {
    target: ConnectTarget,
    /// The path of the CLI on PATH, or `None` when it is not found.
    path: Option<PathBuf>,
    state: ConnectState,
    /// The line after "Connect" or "Copy command".
    result: Option<String>,
}

impl KartaroApp {
    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut group = ButtonGroup::new("theme").outline().small();
        for (i, choice) in ThemeChoice::ALL.into_iter().enumerate() {
            let icon: Icon = match choice {
                ThemeChoice::Light => IconName::Sun.into(),
                ThemeChoice::Dark => IconName::Moon.into(),
                ThemeChoice::System => gpui_kit_assets::IconName::Monitor.into(),
            };
            group = group
                .child(Button::new(("theme", i)).icon(icon).label(theme::label(choice)).selected(self.theme == choice));
        }
        let group = group.on_click(cx.listener(|this, clicked: &Vec<usize>, window, cx| {
            if let Some(choice) = clicked.first().and_then(|i| ThemeChoice::ALL.get(*i)) {
                this.set_theme(*choice, window, cx);
            }
        }));

        let mut waiting = ButtonGroup::new("waiting-statuses").outline().small().multiple(true);
        for (i, status) in Status::ALL.into_iter().enumerate() {
            waiting = waiting.child(
                Button::new(("waiting", i))
                    .label(status.label())
                    .selected(self.config.gui.waiting_statuses.contains(&status)),
            );
        }
        let waiting =
            waiting.on_click(cx.listener(|this, clicked: &Vec<usize>, _, cx| this.set_waiting_statuses(clicked, cx)));

        let project = self.project().map(|p| {
            let key = p.key.clone();
            let archive_key = p.key.clone();
            let wip_key = p.key.clone();
            let archived = p.archived;
            let mut repos = v_flex().gap_1();
            if p.repos.is_empty() {
                repos = repos.child(div().text_sm().text_color(cx.theme().muted_foreground).child("No repository"));
            }
            for r in &p.repos {
                repos = repos.child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .child(Icon::new(gpui_kit_assets::IconName::Link).xsmall())
                        .child(div().truncate().child(r.clone())),
                );
            }
            v_flex()
                .gap_3()
                .child(section_label("Project", cx))
                .child(
                    v_flex()
                        .gap_1()
                        .child(div().text_sm().child("Name"))
                        .child(
                            h_flex().gap_2().child(div().flex_1().child(Input::new(&self.project_name_input))).child(
                                Button::new("rename-project")
                                    .label("Save")
                                    .primary()
                                    .small()
                                    .on_click(cx.listener(|this, _, _, cx| this.save_project_name(cx))),
                            ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("Task IDs keep the key {}.", p.key)),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex().flex_1().child(div().text_sm().child("Agents can finish")).child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Agents can move tasks to Done and Closed."),
                            ),
                        )
                        .child(Switch::new("agents-finish").checked(p.agents_can_finish).on_click(cx.listener(
                            move |this, value: &bool, _, cx| {
                                let (key, value) = (key.clone(), *value);
                                this.write(cx, |svc| svc.set_agents_can_finish(&key, value));
                            },
                        ))),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex().flex_1().child(div().text_sm().child("WIP limit for doing")).child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Maximum cards in Doing, all agents. 0 = no limit."),
                            ),
                        )
                        .child(div().w(px(64.)).child(Input::new(&self.wip_limit_input)))
                        .child(Button::new("save-wip-limit").label("Save").primary().small().on_click(cx.listener({
                            let key = wip_key.clone();
                            move |this, _, _, cx| {
                                let key = key.clone();
                                this.save_wip_limit(&key, cx);
                            }
                        }))),
                )
                .child(div().text_sm().child("Repositories"))
                .child(repos)
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("link-repo")
                                .icon(IconName::Folder)
                                .label("Link repository folder…")
                                .outline()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.pick_repo_folder(cx))),
                        )
                        .child(
                            Button::new("archive-project")
                                .label(if archived { "Unarchive" } else { "Archive" })
                                .outline()
                                .small()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let key = archive_key.clone();
                                    if this.write(cx, |svc| svc.archive_project(&key, !archived)) && !archived {
                                        window.close_dialog(cx);
                                    }
                                })),
                        ),
                )
                .child(
                    h_flex().justify_end().child(
                        Button::new("delete-project")
                            .icon(IconName::Delete)
                            .label(if self.confirm_delete_project {
                                "Click again to delete project"
                            } else {
                                "Delete project"
                            })
                            .danger()
                            .when(!self.confirm_delete_project, |b| b.ghost())
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.delete_project(window, cx))),
                    ),
                )
        });
        let columns = self.project().map(|p| {
            let key = p.key.clone();
            let list = self.config.gui.columns_for(&key);
            let mut section = v_flex().gap_2().child(section_label("Columns", cx)).child(
                div().text_xs().text_color(cx.theme().muted_foreground).child(
                    "The visible columns in their order. A hidden column shows as a thin strip on the board; a click on the strip shows it again.",
                ),
            );
            for status in Status::ALL {
                let position = list.iter().position(|s| *s == status);
                let mut row = h_flex().gap_2().items_center().child(
                    Checkbox::new(("column", status.index()))
                        .checked(position.is_some())
                        .label(status.label())
                        .on_click(cx.listener({
                            let key = key.clone();
                            move |this, value: &bool, _, cx| {
                                // The list comes from the config, so two clicks before a render do not lose one change.
                                let mut next = this.config.gui.columns_for(&key);
                                if *value {
                                    super::add_column(&mut next, status);
                                } else {
                                    next.retain(|s| *s != status);
                                }
                                this.save_columns(&key, next, cx);
                            }
                        })),
                );
                row = row.child(div().flex_1());
                if let Some(pos) = position {
                    row = row
                        .child(
                            Button::new(("column-up", status.index()))
                                .icon(IconName::ArrowUp)
                                .ghost()
                                .xsmall()
                                .disabled(pos == 0)
                                .on_click(cx.listener({
                                    let key = key.clone();
                                    move |this, _, _, cx| {
                                        let mut next = this.config.gui.columns_for(&key);
                                        if let Some(pos) = next.iter().position(|s| *s == status)
                                            && pos > 0
                                        {
                                            next.swap(pos, pos - 1);
                                            this.save_columns(&key, next, cx);
                                        }
                                    }
                                })),
                        )
                        .child(
                            Button::new(("column-down", status.index()))
                                .icon(IconName::ArrowDown)
                                .ghost()
                                .xsmall()
                                .disabled(pos + 1 == list.len())
                                .on_click(cx.listener({
                                    let key = key.clone();
                                    move |this, _, _, cx| {
                                        let mut next = this.config.gui.columns_for(&key);
                                        if let Some(pos) = next.iter().position(|s| *s == status)
                                            && pos + 1 < next.len()
                                        {
                                            next.swap(pos, pos + 1);
                                            this.save_columns(&key, next, cx);
                                        }
                                    }
                                })),
                        );
                }
                section = section.child(row);
            }
            section.into_any_element()
        });
        let agents = self.agents.iter().enumerate().fold(
            v_flex().gap_3().child(section_label("Agents", cx)).child(
                div().text_xs().text_color(cx.theme().muted_foreground).child(
                    "Connect the MCP server of Kartaro to the agent CLIs. The status comes from the CLI config files.",
                ),
            ),
            |section, (i, row)| {
                let found = row.path.is_some();
                let state_color = match row.state {
                    ConnectState::Connected => theme::status_color(Status::Done, cx),
                    ConnectState::NotConnected => cx.theme().muted_foreground,
                    ConnectState::Unknown => theme::priority_color(Some(1), cx),
                };
                let place = match &row.path {
                    Some(path) => path.display().to_string(),
                    None => "Not found on PATH".to_string(),
                };
                let button = if found {
                    Button::new(("connect-agent", i))
                        .label("Connect")
                        .outline()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| this.connect_agent(i, cx)))
                } else {
                    Button::new(("copy-command-agent", i))
                        .label("Copy command")
                        .outline()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| this.copy_agent_command(i, cx)))
                };
                section.child(
                    h_flex()
                        .gap_3()
                        .items_start()
                        .child(
                            div()
                                .w(px(96.))
                                .flex_none()
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(row.target.name),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(place))
                                .child(div().text_xs().text_color(state_color).child(row.state.label()))
                                .when_some(row.result.clone(), |d, result| d.child(div().text_xs().child(result))),
                        )
                        .child(button),
                )
            },
        );
        let mut agents = agents;
        if !self.prompt_inputs.is_empty() {
            agents = agents.child(
                div().text_xs().text_color(cx.theme().muted_foreground).child(
                    "Prompt for \"Send to agent\" in the task dialog. {ref} becomes the task reference. An empty field uses the default.",
                ),
            );
            for (i, (agent, input)) in self.prompt_inputs.iter().enumerate() {
                let name = agent.clone();
                agents = agents.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .w(px(96.))
                                .flex_none()
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(agent.clone()),
                        )
                        .child(div().flex_1().min_w_0().child(Input::new(input)))
                        .child(Button::new(("save-agent-prompt", i)).label("Save").outline().small().on_click(
                            cx.listener(move |this, _, _, cx| {
                                let name = name.clone();
                                this.save_agent_prompt(i, &name, cx);
                            }),
                        )),
                );
            }
        }
        let appearance =
            v_flex()
                .gap_3()
                .child(section_label("Appearance", cx))
                .child(div().text_sm().child("Theme"))
                .child(group)
                .child(
                    h_flex()
                        .gap_3()
                        .child(v_flex().flex_1().child(div().text_sm().child("Sounds")).child(
                            div().text_xs().text_color(cx.theme().muted_foreground).child(
                                "Play a sound when an agent asks you, sends a card to review or a lease expires.",
                            ),
                        ))
                        .child(
                            Switch::new("sounds")
                                .checked(self.config.gui.sounds)
                                .on_click(cx.listener(move |this, value: &bool, _, cx| this.set_sounds(*value, cx))),
                        ),
                )
                .into_any_element();
        let waiting_section =
            v_flex()
                .gap_3()
                .child(section_label("Waiting for me", cx))
                .child(div().text_sm().child("Statuses that wait for you"))
                .child(waiting)
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                    "The menu bar count, the Dock badge, the notifications and \"Waiting for me\" use this list.",
                ))
                .into_any_element();
        let my_tasks_section = v_flex()
            .gap_3()
            .child(section_label("My tasks", cx))
            .child(div().text_sm().child("Query for \"My tasks\""))
            .child(
                h_flex().gap_2().child(div().flex_1().child(Input::new(&self.my_tasks_input))).child(
                    Button::new("save-my-tasks")
                        .label("Save")
                        .primary()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.save_my_tasks_query(cx))),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Uses the search syntax. An empty query hides the view."),
            )
            .into_any_element();
        let quick_add_section = v_flex()
            .gap_3()
            .child(section_label("Quick add", cx))
            .child(div().text_sm().child("Global shortcut"))
            .child(
                h_flex().gap_2().child(div().flex_1().child(Input::new(&self.quick_add_input))).child(
                    Button::new("save-quick-add")
                        .label("Save")
                        .primary()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.save_quick_add(cx))),
                ),
            )
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                "Opens a small window that adds a card to Backlog. Use a modifier and a key, for example cmd-shift-k. Empty turns it off.",
            ))
            .into_any_element();
        let agents = agents.into_any_element();
        let archived_projects = self.svc.list_archived_projects().unwrap_or_default();
        let archived_section = (!archived_projects.is_empty()).then(|| {
            v_flex().gap_2().child(section_label("Archived projects", cx)).children(archived_projects.into_iter().map(
                |p| {
                    let key = p.key.clone();
                    let id = p.id as u64;
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().text_sm().truncate().child(format!("{} ({})", p.name, p.key)))
                        .child(Button::new(("unarchive", id)).label("Unarchive").outline().small().on_click(
                            cx.listener(move |this, _, _, cx| {
                                let key = key.clone();
                                this.write(cx, |svc| svc.archive_project(&key, false));
                            }),
                        ))
                },
            ))
        });
        let mut agents = Some(agents);
        let mut body = v_flex().gap_6().pb_2();
        if self.settings_agents_first {
            body = body.children(agents.take());
        }
        body = body.child(appearance).child(waiting_section).child(my_tasks_section).child(quick_add_section);
        if let Some(agents) = agents.take() {
            body = body.child(agents);
        }
        body.children(project).children(columns).children(archived_section).into_any_element()
    }

    /// Loads one prompt field per agent of the board (G-46).
    pub(super) fn refresh_prompt_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let agents = self.svc.agents().unwrap_or_default();
        self.prompt_inputs = agents
            .into_iter()
            .map(|agent| {
                let text = self.config.prompt_for(&agent);
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("Prompt for {ref}"));
                input.update(cx, |s, cx| s.set_value(text, window, cx));
                (agent, input)
            })
            .collect();
    }

    /// Saves the prompt of the agent at `index` in `config.toml` (G-46).
    pub(super) fn save_agent_prompt(&mut self, index: usize, agent: &str, cx: &mut Context<Self>) {
        let Some((_, input)) = self.prompt_inputs.get(index) else { return };
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            self.config.agent_prompts.remove(agent);
        } else {
            self.config.agent_prompts.insert(agent.to_string(), text);
        }
        if let Err(e) = kartaro_core::config::save(&kartaro_core::db::home_dir(), &self.config) {
            self.error(e.to_string(), cx);
        }
        cx.notify();
    }

    /// Turns the system sounds on or off and saves `config.toml` (G-42).
    pub(super) fn set_sounds(&mut self, on: bool, cx: &mut Context<Self>) {
        self.config.gui.sounds = on;
        if let Err(e) = kartaro_core::config::save(&kartaro_core::db::home_dir(), &self.config) {
            self.error(e.to_string(), cx);
        }
        cx.notify();
    }

    pub(super) fn save_wip_limit(&mut self, key: &str, cx: &mut Context<Self>) {
        let text = self.wip_limit_input.read(cx).value().trim().to_string();
        let value: i64 = match text.parse() {
            Ok(v) if v >= 0 => v,
            _ => return self.error("WIP limit must be a number of 0 or more", cx),
        };
        self.write(cx, |svc| svc.set_wip_limit(&Actor::Human, key, value));
    }

    pub(super) fn save_project_name(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.project().map(|p| p.key.clone()) else { return };
        let name = self.project_name_input.read(cx).value().trim().to_string();
        self.write(cx, |svc| svc.rename_project(&key, &name));
    }

    pub(super) fn delete_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.confirm_delete_project {
            self.confirm_delete_project = true;
            return cx.notify();
        }
        self.confirm_delete_project = false;
        let Some(key) = self.project().map(|p| p.key.clone()) else { return };
        if self.write(cx, |svc| svc.delete_project(&Actor::Human, &key, false)) {
            window.close_dialog(cx);
        }
    }

    /// Reads the PATH and the state of the three agent CLIs for Settings → Agents (G-40).
    /// The reads run in the background, because the login shell can take one second or more.
    pub(super) fn refresh_agents(&mut self, cx: &mut Context<Self>) {
        let exe = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
        let exe = exe.as_deref().and_then(|p| p.to_str()).unwrap_or("kartaro").to_string();
        cx.spawn(async move |this, cx| {
            let rows = cx
                .background_spawn(async move {
                    let path = connect::login_shell_path();
                    let home = connect::user_home();
                    connect::targets(&exe)
                        .into_iter()
                        .map(|target| {
                            let found = connect::find_on_path(target.bin, path);
                            let state = connect::status(&target, &home);
                            AgentRow { target, path: found, state, result: None }
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // A row that has a result now keeps it (a command that is in progress).
                let rows = rows
                    .into_iter()
                    .map(|mut row| {
                        row.result =
                            this.agents.iter().find(|r| r.target.bin == row.target.bin).and_then(|r| r.result.clone());
                        row
                    })
                    .collect();
                this.agents = rows;
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs the registration command of the agent CLI at `index` and shows the result (G-40).
    /// The command runs in the background. It uses the path found on the `PATH` of the login shell,
    /// because the `PATH` of a GUI app from the Dock is short.
    pub(super) fn connect_agent(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.agents.get(index) else { return };
        let Some(bin) = row.path.clone() else { return };
        let args = row.target.args.clone();
        let target = row.target.clone();
        if let Some(row) = self.agents.get_mut(index) {
            row.result = Some("Running…".into());
        }
        cx.notify();
        let path = connect::login_shell_path().to_string();
        cx.spawn(async move |this, cx| {
            let output =
                cx.background_spawn(async move { Command::new(bin).args(&args).env("PATH", path).output() }).await;
            let result = match output {
                Ok(out) if out.status.success() => "Registered".to_string(),
                Ok(out) => {
                    let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    let line = text.lines().next().unwrap_or("").to_string();
                    if line.is_empty() { format!("Failed: {}", out.status) } else { format!("Failed: {line}") }
                }
                Err(e) => format!("Failed: {e}"),
            };
            let _ = this.update(cx, |this, cx| {
                let home = connect::user_home();
                // The row is found by the CLI name: the list can be new when Settings opened again.
                if let Some(row) = this.agents.iter_mut().find(|r| r.target.bin == target.bin) {
                    row.state = connect::status(&target, &home);
                    row.result = Some(result);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Copies the command of the agent CLI at `index` to the clipboard.
    pub(super) fn copy_agent_command(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.agents.get_mut(index) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(row.target.command.clone()));
        row.result = Some("Copied".to_string());
        cx.notify();
    }
}
