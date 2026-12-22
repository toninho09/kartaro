//! The Agents page of Settings: Connect (G-40), the prompts of "Send to agent" (G-46) and the
//! commands of "Run agent" (G-86, G-89).

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme, Disableable, IconName, Sizable, h_flex, v_flex};
use kartaro_core::Status;
use kartaro_core::config::{self, AgentCommands, RunMode, TerminalApp};
use kartaro_core::connect::{self, ConnectState, ConnectTarget};

use super::{choice, hint, page, rows, setting_row, settings_group};
use crate::app::KartaroApp;
use crate::theme;
use crate::theme::px;

/// The result text of a registration command that runs.
const RUNNING: &str = "Running…";
/// The width of the agent name at the start of a row.
const NAME_W: f32 = 96.;

/// One row of Settings → Agents (G-40).
pub(in crate::app) struct AgentRow {
    target: ConnectTarget,
    /// The path of the CLI on PATH, or `None` when it is not found.
    path: Option<PathBuf>,
    state: ConnectState,
    /// The line after "Connect" or "Copy command".
    result: Option<String>,
}

/// The agent name at the start of a row.
fn name_cell(name: impl Into<gpui::SharedString>) -> impl IntoElement {
    div().w(px(NAME_W)).flex_none().text_sm().font_weight(gpui::FontWeight::MEDIUM).child(name.into())
}

impl KartaroApp {
    pub(super) fn render_agents_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut connect_rows = Vec::new();
        for (i, row) in self.agents.iter().enumerate() {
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
            connect_rows.push(
                h_flex()
                    .gap_3()
                    .py_2()
                    .items_center()
                    .child(name_cell(row.target.name))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(div().text_xs().text_color(state_color).child(row.state.label()))
                            .child(div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(place))
                            .when_some(row.result.clone(), |d, result| d.child(div().text_xs().child(result))),
                    )
                    .child(button)
                    .into_any_element(),
            );
        }
        if connect_rows.is_empty() {
            connect_rows.push(hint("Looking for the agent CLIs…", cx));
        }
        let connect = v_flex()
            .child(hint(
                "Connect the MCP server of Kartaro to the agent CLIs. The status comes from the CLI config files.",
                cx,
            ))
            .child(rows(connect_rows, cx));

        let mut prompts = vec![hint(
            "The prompt of \"Send to agent\" in the task dialog. {ref} becomes the task reference. An empty field uses the default.",
            cx,
        )];
        for (i, (agent, input)) in self.prompt_inputs.iter().enumerate() {
            let name = agent.clone();
            prompts.push(
                h_flex()
                    .gap_2()
                    .py_1p5()
                    .items_center()
                    .child(name_cell(agent.clone()))
                    .child(div().flex_1().min_w_0().child(Input::new(input)))
                    .child(Button::new(("save-agent-prompt", i)).label("Save").outline().small().on_click(cx.listener(
                        move |this, _, _, cx| {
                            let name = name.clone();
                            this.save_agent_prompt(i, &name, cx);
                        },
                    )))
                    .into_any_element(),
            );
        }

        let mut terminals = h_flex().gap_1();
        for (i, app) in TerminalApp::ALL.iter().copied().enumerate() {
            terminals = terminals.child(
                choice(("terminal-app", i), app.label(), self.config.gui.terminal_app == app)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_terminal_app(app, cx))),
            );
        }
        let muted = cx.theme().muted_foreground;
        let column = |text: &'static str| div().flex_1().min_w_0().text_xs().text_color(muted).child(text);
        // The custom agent is after the known agents. Its row also has "Remove" (G-97), and all the
        // rows keep the same width for the buttons, so the columns align.
        let known = config::RUN_AGENTS.len();
        let buttons_w = px(if self.command_inputs.len() > known { 128. } else { 52. });
        let mut commands = v_flex().gap_1p5().py_2().child(
            h_flex()
                .gap_2()
                .child(div().w(px(NAME_W)).flex_none())
                .child(column("In a terminal and in Kartaro"))
                .child(column("Headless"))
                .child(div().w(buttons_w).flex_none()),
        );
        for (i, (bin, terminal, headless)) in self.command_inputs.iter().enumerate() {
            let bin = bin.clone();
            let show_bin = bin.clone();
            let show = Checkbox::new(("show-agent", i))
                .label(bin.clone())
                .checked(!self.config.hidden_agents.contains(&bin))
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    this.config.show_agent(&show_bin, *checked);
                    this.save_config(cx);
                    cx.notify();
                }));
            commands =
                commands.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().w(px(NAME_W)).flex_none().child(show))
                        .child(div().flex_1().min_w_0().child(Input::new(terminal)))
                        .child(div().flex_1().min_w_0().child(Input::new(headless)))
                        .child(
                            h_flex()
                                .w(buttons_w)
                                .flex_none()
                                .gap_1()
                                .child(
                                    Button::new(("save-agent-command", i)).label("Save").outline().small().on_click(
                                        cx.listener(move |this, _, _, cx| this.save_agent_command(i, &bin, cx)),
                                    ),
                                )
                                .when(i >= known, |row| {
                                    row.child(
                                        Button::new("remove-custom-agent").label("Remove").ghost().small().on_click(
                                            cx.listener(|this, _, window, cx| this.remove_custom_agent(window, cx)),
                                        ),
                                    )
                                }),
                        ),
                );
        }
        let custom = h_flex().gap_2().child(div().w(px(200.)).child(Input::new(&self.custom_agent_input))).child(
            Button::new("save-custom-agent")
                .label("Save")
                .outline()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.save_custom_agent(window, cx))),
        );
        let run = rows(
            [
                setting_row("Terminal app", Some("The app of \"In terminal\"."), terminals, cx),
                v_flex()
                    .child(hint(
                        "The commands of \"Run agent\". {prompt} becomes the prompt of the agent. An empty field uses the default. Clear a checkbox to hide the agent in the menus and the commands.",
                        cx,
                    ))
                    .child(commands)
                    .into_any_element(),
                setting_row(
                    "Custom agent",
                    Some("The command of one more agent CLI. It gets its own row above."),
                    custom,
                    cx,
                ),
            ],
            cx,
        );

        let mut groups = vec![settings_group(IconName::Bot.into(), "Connect", connect, cx)];
        if !self.prompt_inputs.is_empty() {
            groups.push(settings_group(
                gpui_kit_assets::IconName::MessageSquare.into(),
                "Send to agent",
                rows(prompts, cx),
                cx,
            ));
        }
        groups.push(settings_group(gpui_kit_assets::IconName::Rocket.into(), "Run agent", run, cx));
        page(groups)
    }

    /// Loads one prompt field per agent of the board (G-46).
    pub(in crate::app) fn refresh_prompt_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
    fn save_agent_prompt(&mut self, index: usize, agent: &str, cx: &mut Context<Self>) {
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

    /// Loads the "Run agent" command fields: one pair for each agent CLI (G-86).
    pub(in crate::app) fn refresh_command_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            .all_agents()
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

    /// Removes the custom agent and its command fields (G-97).
    fn remove_custom_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.remove_custom_agent();
        self.save_config(cx);
        self.refresh_command_inputs(window, cx);
        self.notice("Removed the custom agent", cx);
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

    /// Reads the PATH and the state of the agent CLIs of "Connect" for Settings → Agents (G-40).
    /// The reads run in the background, because the login shell can take one second or more.
    pub(in crate::app) fn refresh_agents(&mut self, cx: &mut Context<Self>) {
        let exe = connect::kartaro_exe().ok();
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
    fn connect_agent(&mut self, index: usize, cx: &mut Context<Self>) {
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
            let exe = connect::kartaro_exe().ok();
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
    fn copy_agent_command(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.agents.get_mut(index) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(row.target.command.clone()));
        row.result = Some("Copied".to_string());
        cx.notify();
    }
}
