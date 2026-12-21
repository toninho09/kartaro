//! The body of the "Settings" dialog: appearance, the waiting statuses, the menu bar counters
//! and the settings of the current project.

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Window, div, px};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::config::{self, AgentCommands, MenuBarFormat, RunMode, TerminalApp, ThemeChoice};
use kartaro_core::connect::{self, ConnectState, ConnectTarget};
use kartaro_core::{Actor, Status};

use super::KartaroApp;
use crate::theme;

/// The keys of a shortcut for the display, for example `["⌘", "⇧", "K"]` (G-57).
fn shortcut_caps(text: &str) -> Vec<String> {
    text.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "cmd" => "⌘".to_string(),
            "ctrl" => "⌃".to_string(),
            "alt" => "⌥".to_string(),
            "shift" => "⇧".to_string(),
            "space" => "Space".to_string(),
            "enter" | "return" => "↩".to_string(),
            "tab" => "⇥".to_string(),
            "backspace" => "⌫".to_string(),
            "escape" => "Esc".to_string(),
            other => other.to_uppercase(),
        })
        .collect()
}

/// One key of the shortcut display (G-57).
fn key_cap(text: String, cx: &gpui::App) -> impl IntoElement + use<> {
    div()
        .px_1p5()
        .py_0p5()
        .rounded(px(4.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(text)
}

/// The result text of a registration command that runs.
const RUNNING: &str = "Running…";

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
        let mut group = h_flex().gap_1();
        for (i, choice) in ThemeChoice::ALL.into_iter().enumerate() {
            let icon: Icon = match choice {
                ThemeChoice::Light => IconName::Sun.into(),
                ThemeChoice::Dark => IconName::Moon.into(),
                ThemeChoice::System => gpui_kit_assets::IconName::Monitor.into(),
            };
            let picked = self.theme == choice;
            group = group.child(
                Button::new(("theme", i))
                    .icon(icon)
                    .label(theme::label(choice))
                    .when(picked, |b| b.primary())
                    .when(!picked, |b| b.outline())
                    .small()
                    .on_click(cx.listener(move |this, _, window, cx| this.set_theme(choice, window, cx))),
            );
        }

        let mut waiting = h_flex().flex_wrap().gap_1();
        for (i, status) in Status::ALL.into_iter().enumerate() {
            let picked = self.config.gui.waiting_statuses.contains(&status);
            waiting = waiting.child(
                Button::new(("waiting", i))
                    .label(status.label())
                    .when(picked, |b| b.primary())
                    .when(!picked, |b| b.outline())
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_waiting_status(status, cx))),
            );
        }

        let mut formats = h_flex().flex_wrap().gap_1();
        for (i, format) in MenuBarFormat::ALL.into_iter().enumerate() {
            let picked = self.config.gui.menubar_format == format;
            formats = formats.child(
                Button::new(("menubar-format", i))
                    .label(format.label())
                    .when(picked, |b| b.primary())
                    .when(!picked, |b| b.outline())
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| this.set_menubar_format(format, cx))),
            );
        }

        let project = self.project().map(|p| {
            let key = p.key.clone();
            let archive_key = p.key.clone();
            // A project with tasks stays. The rule is in `Service::delete_project`.
            let task_count = self.project_task_counts.get(&p.id).copied().unwrap_or_default();
            let wip_key = p.key.clone();
            let icon_key = p.key.clone();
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
                    v_flex()
                        .gap_1()
                        .child(div().text_sm().child("Icon"))
                        .child(
                            h_flex().gap_1().flex_wrap().children(
                                std::iter::once(("".to_string(), None))
                                    .chain(
                                        kartaro_core::PROJECT_ICONS
                                            .into_iter()
                                            .map(|name| (name.to_string(), theme::project_icon(name))),
                                    )
                                    .enumerate()
                                    .map(|(i, (name, icon))| {
                                        let picked = p.icon == name;
                                        let button = Button::new(("project-icon", i))
                                            .small()
                                            .when(picked, |b| b.primary())
                                            .when(!picked, |b| b.outline());
                                        let button = match icon {
                                            Some(icon) => button.icon(icon).tooltip(name.clone()),
                                            None => button.label("Letter"),
                                        };
                                        let button_key = icon_key.clone();
                                        let button_name = name.clone();
                                        button.on_click(cx.listener(move |this, _, _, cx| {
                                            this.save_project_icon(&button_key, &button_name, cx);
                                        }))
                                    }),
                            ),
                        )
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                            "The icon shows in the sidebar and the header. \"Letter\" shows the first letter of the key.",
                        )),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex().flex_1().min_w_0().child(div().text_sm().child("Agents can finish")).child(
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
                            v_flex().flex_1().min_w_0().child(div().text_sm().child("WIP limit for doing")).child(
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
                .child(
                    v_flex()
                        .gap_1()
                        .child(div().text_sm().child("Check command"))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(Input::new(&self.check_command_input)))
                                .child(div().w(px(64.)).child(Input::new(&self.check_timeout_input)))
                                .child(div().text_xs().text_color(cx.theme().muted_foreground).child("s"))
                                .child(Button::new("save-check").label("Save").primary().small().on_click(
                                    cx.listener({
                                        let key = p.key.clone();
                                        move |this, _, _, cx| {
                                            let key = key.clone();
                                            this.save_check(&key, cx);
                                        }
                                    }),
                                )),
                        )
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                            "An agent move to Review runs this command in the folder of the agent first. A failure stops the move. Empty = no check. The number is the time limit in seconds.",
                        )),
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
                            .disabled(task_count > 0)
                            .when(task_count > 0, |b| {
                                b.tooltip(format!("{task_count} tasks; delete the tasks first"))
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.delete_project(window, cx))),
                    ),
                )
        });
        let columns = self.project().map(|p| {
            let key = p.key.clone();
            let list = self.config.gui.columns_for(&key);
            let mut section = v_flex().gap_2().child(
                div().text_xs().text_color(cx.theme().muted_foreground).child(
                    "The visible columns in their order. A hidden column shows as a thin strip on the board; a click on the strip shows it again.",
                ),
            );
            for status in Status::ALL {
                let position = list.iter().position(|s| *s == status);
                let mut row = h_flex().gap_2().items_center().child(
                    Checkbox::new(("column", status.index()))
                        .checked(position.is_some())
                        // A board keeps at least one visible column.
                        .disabled(position.is_some() && list.len() == 1)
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
                                if !next.is_empty() {
                                    this.save_columns(&key, next, cx);
                                }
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
            v_flex().gap_3().child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                "Connect the MCP server of Kartaro to the agent CLIs. The status comes from the CLI config files.",
            )),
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
                        .disabled(row.result.as_deref() == Some(RUNNING))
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
        // "Run agent" (G-86): the terminal app and the command of each CLI.
        let mut terminals = h_flex().gap_1();
        for (i, app) in TerminalApp::ALL.into_iter().enumerate() {
            let picked = self.config.gui.terminal_app == app;
            terminals = terminals.child(
                Button::new(("terminal-app", i))
                    .label(app.label())
                    .when(picked, |b| b.primary())
                    .when(!picked, |b| b.outline())
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| this.set_terminal_app(app, cx))),
            );
        }
        agents = agents
            .child(div().text_sm().child("Run agent"))
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                "The commands of \"Run agent\" in the task menu: in a terminal window and with no window (headless). {prompt} becomes the prompt of the agent. An empty field uses the default.",
            ))
            .child(h_flex().gap_2().items_center().child(div().text_sm().child("Terminal app")).child(terminals));
        for (i, (bin, terminal, headless)) in self.command_inputs.iter().enumerate() {
            let label = bin.clone();
            let bin = bin.clone();
            agents = agents.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().w(px(96.)).flex_none().text_sm().font_weight(gpui::FontWeight::MEDIUM).child(label))
                    .child(div().flex_1().min_w_0().child(Input::new(terminal)))
                    .child(div().flex_1().min_w_0().child(Input::new(headless)))
                    .child(
                        Button::new(("save-agent-command", i))
                            .label("Save")
                            .outline()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| this.save_agent_command(i, &bin, cx))),
                    ),
            );
        }
        agents = agents.child(
            h_flex()
                .gap_2()
                .items_center()
                .child(div().w(px(96.)).flex_none().text_sm().child("Custom agent"))
                .child(div().flex_1().min_w_0().child(Input::new(&self.custom_agent_input)))
                .child(
                    Button::new("save-custom-agent")
                        .label("Save")
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.save_custom_agent(window, cx))),
                ),
        );
        let appearance =
            v_flex()
                .gap_3()
                .child(div().text_sm().child("Theme"))
                .child(group)
                .child(
                    h_flex()
                        .gap_3()
                        .child(v_flex().flex_1().min_w_0().child(div().text_sm().child("Sounds")).child(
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
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex().flex_1().min_w_0().child(div().text_sm().child("Celebration")).child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Show confetti when a move empties the Review column."),
                            ),
                        )
                        .child(
                            Switch::new("celebrations").checked(self.config.gui.celebrations).on_click(
                                cx.listener(move |this, value: &bool, _, cx| this.set_celebrations(*value, cx)),
                            ),
                        ),
                )
                .into_any_element();
        let waiting_section =
            v_flex()
                .gap_3()
                .child(div().text_sm().child("Statuses that wait for you"))
                .child(waiting)
                .child(div().text_sm().child("Menu bar counters"))
                .child(formats)
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                    "The menu bar counters, the Dock badge and the notifications use this list. The sidebar count and the feed count the open questions.",
                ))
                .into_any_element();
        let my_tasks_section = v_flex()
            .gap_3()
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
        let shortcut = self.config.gui.quick_add_shortcut();
        let recording = self.shortcut_recording;
        let accent = theme::hex(theme::ACCENT);
        let mut recorder = h_flex()
            .id("quick-add-shortcut")
            .w(px(320.))
            .h(px(32.))
            .flex_none()
            .px_2()
            .gap_1()
            .items_center()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(if recording { accent } else { cx.theme().border })
            .bg(cx.theme().input_background())
            .cursor_pointer()
            .hover(|d| d.border_color(accent))
            .on_click(cx.listener(|this, _, _, cx| {
                this.shortcut_recording = true;
                cx.notify();
            }));
        if recording {
            recorder = recorder.child(div().text_sm().text_color(cx.theme().muted_foreground).child("Press the keys…"));
        } else if let Some(text) = &shortcut {
            for cap in shortcut_caps(text) {
                recorder = recorder.child(key_cap(cap, cx));
            }
        } else {
            recorder = recorder.child(div().text_sm().text_color(cx.theme().muted_foreground).child("Not set"));
        }
        let mut row = h_flex().gap_2().child(recorder);
        if shortcut.is_some() && !recording {
            row = row.child(
                Button::new("clear-quick-add")
                    .label("Clear")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.set_quick_add(None, cx))),
            );
        }
        let quick_add_section = v_flex()
            .gap_3()
            .child(div().text_sm().child("Global shortcut"))
            .child(row)
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                "Click the field and press a key combination, for example cmd-shift-k. Esc cancels. Backspace clears.",
            ))
            .into_any_element();
        let agents = agents.into_any_element();
        let archived_section = (!self.archived_projects.is_empty()).then(|| {
            v_flex().gap_2().children(self.archived_projects.iter().map(|p| {
                let key = p.key.clone();
                let id = p.id as u64;
                h_flex()
                    .gap_2()
                    .child(div().flex_1().text_sm().truncate().child(format!("{} ({})", p.name, p.key)))
                    .child(Button::new(("unarchive", id)).label("Unarchive").outline().small().on_click(cx.listener(
                        move |this, _, _, cx| {
                            let key = key.clone();
                            this.write(cx, |svc| svc.archive_project(&key, false));
                        },
                    )))
            }))
        });
        let mut agents = Some(settings_group(IconName::Bot.into(), "Agents", agents, cx));
        let mut body = v_flex().gap_5().pb_2();
        if self.settings_agents_first {
            body = body.children(agents.take());
        }
        body = body
            .child(settings_group(IconName::Palette.into(), "Appearance", appearance, cx))
            .child(settings_group(IconName::Inbox.into(), "Waiting for me", waiting_section, cx))
            .child(settings_group(IconName::User.into(), "My tasks", my_tasks_section, cx))
            .child(settings_group(Icon::new(gpui_kit_assets::IconName::Keyboard), "Quick add", quick_add_section, cx));
        if let Some(agents) = agents.take() {
            body = body.child(agents);
        }
        body.children(project.map(|p| settings_group(IconName::Folder.into(), "Project", p, cx)))
            .children(columns.map(|c| settings_group(Icon::new(gpui_kit_assets::IconName::Kanban), "Columns", c, cx)))
            .children(
                archived_section
                    .map(|a| settings_group(Icon::new(gpui_kit_assets::IconName::Archive), "Archived projects", a, cx)),
            )
            .into_any_element()
    }

    /// Reads the lists of the Settings dialog: the archived projects and the count of tasks of each
    /// project. `open_settings_dialog` and the reload (while the dialog is open) call it. Thus a
    /// render of the dialog reads no SQL.
    pub(super) fn reload_settings_lists(&mut self) {
        self.archived_projects = self.svc.list_archived_projects().unwrap_or_default();
        self.project_task_counts =
            self.projects.iter().map(|p| (p.id, self.svc.count_tasks(Some(p.id), "").unwrap_or_default())).collect();
    }

    /// Loads one prompt field per agent of the board (G-46).
    pub(super) fn refresh_prompt_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let agents = self.agent_names.clone();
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
        self.save_config(cx);
        cx.notify();
    }

    /// Turns the system sounds on or off and saves `config.toml` (G-42).
    pub(super) fn set_sounds(&mut self, on: bool, cx: &mut Context<Self>) {
        self.config.gui.sounds = on;
        self.save_config(cx);
        cx.notify();
    }

    /// Turns the celebration on or off and saves `config.toml` (G-42).
    pub(super) fn set_celebrations(&mut self, on: bool, cx: &mut Context<Self>) {
        self.config.gui.celebrations = on;
        self.save_config(cx);
        cx.notify();
    }

    /// Loads the "Run agent" command fields: one pair for each agent CLI (G-86).
    pub(super) fn refresh_command_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = |bin: &str, mode: RunMode, window: &mut Window, cx: &mut Context<Self>| {
            let placeholder = config::default_command(bin, mode);
            let text = self.config.agent_commands.get(bin).map(|c| match mode {
                RunMode::Terminal | RunMode::Kartaro => c.terminal.clone(),
                RunMode::Headless => c.headless.clone(),
            });
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            input.update(cx, |s, cx| s.set_value(text.unwrap_or_default(), window, cx));
            input
        };
        self.command_inputs = self
            .config
            .run_agents()
            .into_iter()
            .map(|(bin, _)| {
                let (terminal, headless) =
                    (field(&bin, RunMode::Terminal, window, cx), field(&bin, RunMode::Headless, window, cx));
                (bin, terminal, headless)
            })
            .collect();
        let custom = self.config.custom_agent.clone();
        self.custom_agent_input.update(cx, |s, cx| s.set_value(custom, window, cx));
    }

    /// Saves the name of the custom agent and shows its command fields (G-89).
    fn save_custom_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.custom_agent = self.custom_agent_input.read(cx).value().trim().to_string();
        self.save_config(cx);
        self.refresh_command_inputs(window, cx);
        self.notice("Saved the custom agent", cx);
    }

    /// Saves the "Run agent" commands of the CLI at `index` in `config.toml` (G-86).
    fn save_agent_command(&mut self, index: usize, bin: &str, cx: &mut Context<Self>) {
        let Some((_, terminal, headless)) = self.command_inputs.get(index) else { return };
        let commands = AgentCommands {
            terminal: terminal.read(cx).value().trim().to_string(),
            headless: headless.read(cx).value().trim().to_string(),
        };
        if commands == AgentCommands::default() {
            self.config.agent_commands.remove(bin);
        } else {
            self.config.agent_commands.insert(bin.to_string(), commands);
        }
        self.save_config(cx);
        self.notice(format!("Saved the commands of {bin}"), cx);
    }

    /// Sets the terminal app of "Run agent" and saves `config.toml` (G-86).
    fn set_terminal_app(&mut self, app: TerminalApp, cx: &mut Context<Self>) {
        self.config.gui.terminal_app = app;
        self.save_config(cx);
        cx.notify();
    }

    /// Saves the check command of the project and its time limit (P-29).
    fn save_check(&mut self, key: &str, cx: &mut Context<Self>) {
        let command = self.check_command_input.read(cx).value().trim().to_string();
        let Ok(timeout) = self.check_timeout_input.read(cx).value().trim().parse::<i64>() else {
            return self.error("the check time limit must be 1 to 3600 seconds", cx);
        };
        if self.write(cx, |svc| svc.set_check(&Actor::Human, key, &command, timeout)) {
            self.notice("Saved the check command", cx);
        }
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

    /// Saves the icon of the project. An empty name gives the first letter (G-59).
    pub(super) fn save_project_icon(&mut self, key: &str, icon: &str, cx: &mut Context<Self>) {
        self.write(cx, |svc| svc.set_project_icon(key, icon));
    }

    /// Saves the color of the project. An empty value gives the color from the key (G-62).
    pub(super) fn save_project_color(&mut self, key: &str, color: &str, cx: &mut Context<Self>) {
        self.write(cx, |svc| svc.set_project_color(key, color));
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

    /// Reads the PATH and the state of the agent CLIs of "Connect" for Settings → Agents (G-40).
    /// The reads run in the background, because the login shell can take one second or more.
    pub(super) fn refresh_agents(&mut self, cx: &mut Context<Self>) {
        let exe = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
        let exe = exe.as_deref().and_then(|p| p.to_str()).unwrap_or("kartaro").to_string();
        cx.spawn(async move |this, cx| {
            let rows = cx
                .background_spawn(async move {
                    let path = connect::login_shell_path();
                    connect::targets(&exe)
                        .into_iter()
                        .map(|target| {
                            let found = connect::find_on_path(target.bin, path);
                            let state = connect::state(&target);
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
        // A second click while the command runs does nothing.
        if row.result.as_deref() == Some(RUNNING) {
            return;
        }
        let Some(bin) = row.path.clone() else { return };
        let target = row.target.clone();
        if let Some(row) = self.agents.get_mut(index) {
            row.result = Some(RUNNING.into());
        }
        cx.notify();
        let path = connect::login_shell_path().to_string();
        cx.spawn(async move |this, cx| {
            let exe = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
            let exe = exe.as_deref().and_then(|p| p.to_str()).unwrap_or("kartaro").to_string();
            let job = target.clone();
            let output = cx.background_spawn(async move { connect::register(&job, &bin, &exe, &path) }).await;
            let result = match output {
                Ok(()) => "Registered".to_string(),
                Err(e) => format!("Failed: {e}"),
            };
            let _ = this.update(cx, |this, cx| {
                // The row is found by the CLI name: the list can be new when Settings opened again.
                if let Some(row) = this.agents.iter_mut().find(|r| r.target.bin == target.bin) {
                    row.state = connect::state(&target);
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

/// A section of the Settings dialog: an icon and a title, then the content in a rounded group (G-78).
fn settings_group(icon: Icon, title: &'static str, content: impl IntoElement, cx: &gpui::App) -> AnyElement {
    let theme = cx.theme();
    let accent = theme::hex(theme::ACCENT);
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .size(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(accent.opacity(0.14))
                        .child(icon.xsmall().text_color(accent)),
                )
                .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child(title)),
        )
        .child(
            div()
                .p_3()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted.opacity(0.5))
                .child(content),
        )
        .into_any_element()
}
