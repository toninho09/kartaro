//! The Agents page of Settings: Connect (G-40) and the commands of "Run agent" (G-86, G-89).
//! Doc: docs/gui/settings/agents.md

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Entity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme, Disableable, IconName, Sizable, h_flex, v_flex};
use kartaro_core::config::{self, AgentCommands, AgentDefaults, AgentOption, RunMode, TerminalApp, WindowsShell};
use kartaro_core::connect::{self, ConnectState, ConnectTarget};
use kartaro_core::{AgentChoice, Status};

use super::{choice, differs, hint, page, rows, setting_row, settings_group};
use crate::app::{AgentMenu, AgentPicked, AgentPicker, KartaroApp, list_value};
use crate::theme;
use crate::theme::px;

/// The result text of a registration command that runs.
const RUNNING: &str = "Running…";
/// The result text while npm installs an ACP adapter.
const INSTALLING: &str = "Installing…";
/// The width of the agent name at the start of a row.
const NAME_W: f32 = 124.;
/// The width of the column "Skip permissions".
const SKIP_W: f32 = 108.;

/// The command fields of one CLI.
pub(in crate::app) struct CommandInputs {
    bin: String,
    terminal: Entity<InputState>,
    acp: Entity<InputState>,
    headless: Entity<InputState>,
    /// How to install the ACP adapter, when it is not on the PATH.
    install: Option<&'static str>,
    /// The state of "Install" (P-81).
    install_result: Option<String>,
}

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
pub(super) fn name_cell(name: impl Into<gpui::SharedString>) -> impl IntoElement {
    div().w(px(NAME_W)).flex_none().text_sm().font_weight(gpui::FontWeight::MEDIUM).child(name.into())
}

impl AgentRow {
    pub(in crate::app) fn name(&self) -> &str {
        self.target.name
    }

    /// The CLI is on the PATH and has the tools of the board.
    pub(in crate::app) fn connected(&self) -> bool {
        self.path.is_some() && matches!(self.state, ConnectState::Connected)
    }
}

impl KartaroApp {
    /// One line for each agent CLI, with "Connect" or "Copy command" (G-40). `installed`: only the
    /// CLIs on the PATH.
    pub(in crate::app) fn connect_rows(&self, installed: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut connect_rows = Vec::new();
        for (i, row) in self.agents.iter().enumerate().filter(|(_, r)| !installed || r.path.is_some()) {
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
                let connected = matches!(row.state, ConnectState::Connected);
                Button::new(("connect-agent", i))
                    .label(if connected { "Reconnect" } else { "Connect" })
                    .map(|b| if connected { b.ghost() } else { b.outline() })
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
        connect_rows
    }

    pub(super) fn render_agents_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut connect_rows = self.connect_rows(false, cx);
        if connect_rows.is_empty() {
            connect_rows.push(hint("Looking for the agent CLIs…", cx));
        }
        let connect = v_flex()
            .child(hint(
                "Connect the MCP server of Kartaro to the agent CLIs. The status comes from the CLI config files.",
                cx,
            ))
            .child(rows(connect_rows, cx));

        let mut terminals = h_flex().gap_1();
        for (i, app) in kartaro_core::platform::TERMINAL_APPS.iter().copied().enumerate() {
            terminals = terminals.child(
                choice(("terminal-app", i), app.label(), self.config.gui.terminal_app == app)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_terminal_app(app, cx))),
            );
        }
        let shell = crate::platform::HAS_SHELL_CHOICE.then(|| {
            let mut shells = h_flex().gap_1();
            for (i, shell) in WindowsShell::ALL.into_iter().enumerate() {
                shells = shells.child(
                    choice(("windows-shell", i), shell.label(), self.config.windows.shell == shell).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.config.windows.shell = shell;
                            this.save_config(cx);
                            cx.notify();
                        }),
                    ),
                );
            }
            let help = "The shell that runs the agents and the check command of each project.";
            setting_row("Shell", Some(help), shells, cx)
        });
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
                .child(column("Conversation (ACP)"))
                .child(column("Headless"))
                .child(div().w(px(SKIP_W)).flex_none().text_xs().text_color(muted).child("Skip permissions"))
                .child(div().w(buttons_w).flex_none()),
        );
        for (i, inputs) in self.command_inputs.iter().enumerate() {
            let CommandInputs { bin, terminal, acp, headless, .. } = inputs;
            let bin = bin.clone();
            let show_bin = bin.clone();
            let show = Checkbox::new(("show-agent", i))
                .label(bin.clone())
                .checked(self.config.shows_agent(&bin))
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    this.config.show_agent(&show_bin, *checked);
                    this.save_config(cx);
                    cx.notify();
                }));
            let skip_bin = bin.clone();
            let skip = self.config.can_skip_permissions(&bin).then(|| {
                Checkbox::new(("skip-permissions", i)).checked(self.config.skip_permissions.contains(&bin)).on_click(
                    cx.listener(move |this, checked: &bool, _, cx| {
                        this.config.set_skip_permissions(&skip_bin, *checked);
                        this.save_config(cx);
                        cx.notify();
                    }),
                )
            });
            commands = commands.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().w(px(NAME_W)).flex_none().child(show))
                    .child(div().flex_1().min_w_0().child(Input::new(terminal)))
                    .child(div().flex_1().min_w_0().child(Input::new(acp)))
                    .child(div().flex_1().min_w_0().child(Input::new(headless)))
                    .child(div().w(px(SKIP_W)).flex_none().children(skip))
                    .child(
                        h_flex()
                            .w(buttons_w)
                            .flex_none()
                            .gap_1()
                            .child(
                                Button::new(("save-agent-command", i))
                                    .label("Save")
                                    .outline()
                                    .small()
                                    .on_click(cx.listener(move |this, _, _, cx| this.save_agent_command(i, &bin, cx))),
                            )
                            .when(i >= known, |row| {
                                row.child(Button::new("remove-custom-agent").label("Remove").ghost().small().on_click(
                                    cx.listener(|this, _, window, cx| this.ask_remove_custom_agent(window, cx)),
                                ))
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
                Some(setting_row("Terminal app", Some("The app of \"In terminal\"."), terminals, cx)),
                shell,
                Some(v_flex()
                    .child(hint(
                        "The commands of \"Run agent\". {prompt} becomes the prompt of the agent. {agent}, {model} and {effort} become the selected options. An empty field uses the default. Clear a checkbox to hide the agent in the menus and the commands.",
                        cx,
                    ))
                    .child(hint(
                        "\"Skip permissions\": the agent changes files and runs all commands without a question, in all the projects. Select it only for an agent that you trust.",
                        cx,
                    ))
                    .child(commands)
                    .into_any_element()),
                Some(setting_row(
                    "Custom agent",
                    Some("The command of one more agent CLI. It gets its own row above."),
                    custom,
                    cx,
                )),
            ]
            .into_iter()
            .flatten(),
            cx,
        );

        let mut grace = h_flex().gap_1();
        for s in [5, 10, 30, 60] {
            grace = grace.child(choice(("stop-grace", s), format!("{s} s"), self.config.stop_grace_s == s).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.config.stop_grace_s = s;
                    this.save_config(cx);
                    cx.notify();
                }),
            ));
        }
        let mut quiet = h_flex().gap_1();
        for (minutes, label) in [(5, "5 min"), (15, "15 min"), (30, "30 min"), (60, "1 hour"), (0, "Never")] {
            let picked = self.config.quiet_minutes == minutes;
            quiet = quiet.child(choice(("quiet-minutes", minutes), label, picked).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.config.quiet_minutes = minutes;
                    this.save_config(cx);
                    cx.notify();
                },
            )));
        }
        let mut stash = h_flex().gap_1();
        for (days, label) in [(1, "1 day"), (7, "7 days"), (30, "30 days"), (0, "Never")] {
            let picked = self.config.merge_stash_days == days;
            stash = stash.child(choice(("stash-days", days), label, picked).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.config.merge_stash_days = days;
                    this.save_config(cx);
                    cx.notify();
                },
            )));
        }
        let cleanup = rows(
            [
                setting_row(
                    "Warn when quiet for",
                    Some(
                        "A headless agent of the workflow with no output and no change on its card. It does not stop.",
                    ),
                    quiet,
                    cx,
                ),
                setting_row(
                    "Force stop after",
                    Some("A cancelled headless agent has this time to end. Then Kartaro kills it."),
                    grace,
                    cx,
                ),
                setting_row(
                    "Delete stashed changes after",
                    Some("Changes in a worktree during the check of a merge go to git stash. Your own entries stay."),
                    stash,
                    cx,
                ),
            ],
            cx,
        );

        page([
            settings_group(IconName::Bot.into(), "Connect", connect, cx),
            settings_group(IconName::Settings2.into(), "Defaults", self.defaults_group(cx), cx),
            settings_group(gpui_kit_assets::IconName::Rocket.into(), "Run agent", run, cx),
            settings_group(gpui_kit_assets::IconName::Clock.into(), "Stop and clean up", cleanup, cx),
        ])
    }

    /// One button for each of `agents` (binary and name). A click selects the default agent.
    pub(in crate::app) fn default_agent_buttons(
        &self,
        agents: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let current = self.config.default_agent();
        h_flex().gap_1().flex_wrap().children(agents.into_iter().enumerate().map(|(i, (bin, name))| {
            choice(("default-agent", i), name, bin == current).on_click(cx.listener(move |this, _, _, cx| {
                this.config.default_agent = bin.clone();
                this.save_config(cx);
                cx.notify();
            }))
        }))
    }

    /// The agent, and the options of each CLI, when the user selects nothing else (P-44).
    fn defaults_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let agents = self.default_agent_buttons(self.config.visible_agents(), cx);
        let mut items = vec![
            super::setting_block(
                "Default agent",
                Some("The plan starts with it. The stages of a workflow with \"Default agent\" use it."),
                agents,
                cx,
            ),
            hint(
                "The options of each CLI. The plans, the workflows and \"Run agent\" use them. A profile is an agent \
                 that you made in the CLI, for example with \"opencode agent create\".",
                cx,
            ),
        ];
        for (bin, picker) in &self.default_pickers {
            if !self.config.shows_agent(bin) {
                continue;
            }
            let d = self.config.agent_defaults.get(bin).cloned().unwrap_or_default();
            let saved =
                AgentChoice { agent: bin.clone(), model: d.model, effort: d.effort, profile: d.profile, member: None };
            picker.update(cx, |p, cx| p.sync(&saved, None, None, cx));
            let takes = [AgentOption::Profile, AgentOption::Model, AgentOption::Effort]
                .into_iter()
                .any(|o| self.config.takes(bin, o, None));
            let row = h_flex()
                .gap_2()
                .py_1p5()
                .child(name_cell(self.agent_label(bin)))
                .child(div().flex_1().min_w_0().when(takes, |d| d.child(picker.clone())).when(!takes, |d| {
                    d.child(hint("Write {agent}, {model} or {effort} in its command to select them.", cx))
                }))
                .children(self.acp_default(bin, cx));
            items.push(v_flex().child(row).children(self.acp_install(bin, cx)).into_any_element());
        }
        if !self.config.custom_agent.is_empty() {
            let save = Button::new("save-custom-models").label("Save").outline().small();
            let save = save.on_click(cx.listener(|this, _, _, cx| this.save_custom_models(cx)));
            let field =
                h_flex().gap_2().child(div().w(px(260.)).child(Input::new(&self.custom_models_input))).child(save);
            let text = "Optional. The names for the list, with commas. Kartaro cannot ask this CLI.";
            items.push(setting_row(format!("Models of {}", self.config.custom_agent), Some(text), field, cx));
        }
        rows(items, cx)
    }

    /// "Use ACP" of a CLI: it opens in a conversation when a stage has no mode of its own (P-80).
    fn acp_default(&self, bin: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.config.can_talk(bin) {
            return None;
        }
        let key = bin.to_string();
        let on = self.config.wants_acp(bin);
        let check = Checkbox::new(gpui::ElementId::Name(format!("acp-default-{bin}").into()))
            .label("Use ACP")
            .checked(on)
            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                this.config.agent_defaults.entry(key.clone()).or_default().acp = *on;
                this.clean_defaults(&key);
                this.save_config(cx);
                cx.notify();
            }));
        Some(div().flex_none().child(check).into_any_element())
    }

    /// The missing ACP adapter of an installed CLI: the command, "Copy command" and "Install" (P-81).
    fn acp_install(&self, bin: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let i = self.command_inputs.iter().position(|c| c.bin == bin)?;
        let command = self.command_inputs[i].install?;
        if !self.agents.iter().any(|r| r.target.bin == bin && r.path.is_some()) {
            return None;
        }
        let result = self.command_inputs[i].install_result.clone();
        let running = result.as_deref() == Some(INSTALLING);
        let copy = Button::new(("copy-acp-install", i)).label("Copy command").ghost().small();
        let copy = copy.on_click(cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(command.to_string()));
            this.notice("Copied the command", cx);
        }));
        let install = Button::new(("acp-install", i)).label("Install").outline().small().disabled(running);
        let install = install.on_click(cx.listener(move |this, _, _, cx| this.install_adapter(i, cx)));
        let muted = cx.theme().muted_foreground;
        let text = v_flex()
            .flex_1()
            .min_w_0()
            .text_xs()
            .child(
                div()
                    .text_color(muted)
                    .child("ACP needs one more program. The agent opens in a terminal until you install it:"),
            )
            .child(div().font_family(cx.theme().mono_font_family.clone()).child(command))
            .children(result.map(|r| div().child(r)));
        Some(
            h_flex()
                .gap_2()
                .pb_2()
                .items_center()
                .child(div().w(px(NAME_W)).flex_none())
                .child(text)
                .child(copy)
                .child(install)
                .into_any_element(),
        )
    }

    /// Installs the ACP adapter of the CLI at `index` in the background and shows the result (P-81).
    fn install_adapter(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.command_inputs.get_mut(index) else { return };
        if row.install_result.as_deref() == Some(INSTALLING) {
            return;
        }
        row.install_result = Some(INSTALLING.into());
        let bin = row.bin.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let job = bin.clone();
            let result = cx
                .background_spawn(async move {
                    let path = kartaro_core::platform::login_shell_path();
                    connect::install_adapter(&job, path)?;
                    let command = config::default_command(&job, RunMode::Acp);
                    let program = command.split(' ').next().unwrap_or_default();
                    match connect::find_on_path(program, path) {
                        Some(_) => Ok(()),
                        None => Err(format!("npm installed {program}, but its folder is not on the PATH")),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The list can be new when Settings opened again.
                let Some(row) = this.command_inputs.iter_mut().find(|c| c.bin == bin) else { return };
                match result {
                    Ok(()) => {
                        (row.install, row.install_result) = (None, None);
                        this.config.missing_adapters.retain(|b| *b != bin);
                        this.notice(format!("Installed ACP for {bin}"), cx);
                    }
                    Err(e) => row.install_result = Some(format!("Failed: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_defaults(&mut self, choice: &AgentChoice, cx: &mut Context<Self>) {
        let d = self.config.agent_defaults.entry(choice.agent.clone()).or_default();
        (d.profile, d.model, d.effort) = (choice.profile.clone(), choice.model.clone(), choice.effort.clone());
        self.clean_defaults(&choice.agent);
        self.save_config(cx);
        cx.notify();
    }

    fn save_custom_models(&mut self, cx: &mut Context<Self>) {
        let bin = self.config.custom_agent.clone();
        let models = list_value(&self.custom_models_input, cx);
        self.config.agent_defaults.entry(bin.clone()).or_default().models = models;
        self.clean_defaults(&bin);
        // The next list shows the new names.
        self.agent_lists.retain(|(_, agent, ..), _| *agent != bin);
        self.save_config(cx);
        self.notice("Saved the models", cx);
    }

    /// `config.toml` keeps no empty section.
    fn clean_defaults(&mut self, bin: &str) {
        if self.config.agent_defaults.get(bin) == Some(&AgentDefaults::default()) {
            self.config.agent_defaults.remove(bin);
        }
    }

    /// Loads the command fields again after a change of the agent `changed`. The other agents keep the text
    /// that the user did not save.
    pub(super) fn refresh_commands_of(&mut self, changed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let fields = |c: &CommandInputs| [c.terminal.clone(), c.acp.clone(), c.headless.clone()];
        let old: Vec<_> =
            self.command_inputs.iter().filter(|c| c.bin != changed).map(|c| (c.bin.clone(), fields(c))).collect();
        self.refresh_command_inputs(window, cx);
        for c in &self.command_inputs {
            let Some((_, old)) = old.iter().find(|(bin, _)| *bin == c.bin) else { continue };
            for (new, old) in fields(c).iter().zip(old) {
                let text = old.read(cx).value();
                new.update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
    }

    /// `true` when a text of the page Agents is not saved.
    pub(super) fn agents_have_changes(&self, cx: &gpui::App) -> bool {
        let custom = &self.config.custom_agent;
        let models = self.config.agent_defaults.get(custom).map(|d| d.models.clone()).unwrap_or_default();
        let none = AgentCommands::default();
        let commands = self.command_inputs.iter().any(|c| {
            let saved = self.config.agent_commands.get(&c.bin).unwrap_or(&none);
            differs(&c.terminal, &saved.terminal, cx)
                || differs(&c.acp, &saved.acp, cx)
                || differs(&c.headless, &saved.headless, cx)
        });
        commands || differs(&self.custom_agent_input, custom, cx) || list_value(&self.custom_models_input, cx) != models
    }

    /// Loads the "Run agent" command fields: one pair for each agent CLI (G-86).
    pub(in crate::app) fn refresh_command_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = |bin: &str, mode: RunMode, window: &mut Window, cx: &mut Context<Self>| {
            let placeholder = config::default_command(bin, mode);
            let text = self.config.agent_commands.get(bin).map(|c| match mode {
                RunMode::Terminal | RunMode::Kartaro => c.terminal.clone(),
                RunMode::Acp => c.acp.clone(),
                RunMode::Headless => c.headless.clone(),
            });
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            input.update(cx, |s, cx| s.set_value(text.unwrap_or_default(), window, cx));
            input
        };
        // The install continues when Settings opens again.
        let installing: Vec<String> = self
            .command_inputs
            .iter()
            .filter(|c| c.install_result.as_deref() == Some(INSTALLING))
            .map(|c| c.bin.clone())
            .collect();
        self.command_inputs = self
            .config
            .all_agents()
            .into_iter()
            .map(|(bin, _)| {
                let command = self.config.command_for(&bin, RunMode::Acp);
                let program = command.split(' ').next().unwrap_or_default();
                let missing = connect::find_on_path(program, kartaro_core::platform::login_shell_path()).is_none();
                CommandInputs {
                    terminal: field(&bin, RunMode::Terminal, window, cx),
                    acp: field(&bin, RunMode::Acp, window, cx),
                    headless: field(&bin, RunMode::Headless, window, cx),
                    // A command of the user can have a different program.
                    install: kartaro_core::acp::install_hint(&bin)
                        .filter(|_| missing && command == config::default_command(&bin, RunMode::Acp)),
                    install_result: installing.contains(&bin).then(|| INSTALLING.into()),
                    bin,
                }
            })
            .collect();
        self.default_pickers.clear();
        for (bin, _) in self.config.all_agents() {
            let picker = AgentPicker::new(AgentMenu::Fixed, window, cx);
            cx.subscribe_in(&picker, window, |this, _, AgentPicked(choice), _, cx| this.save_defaults(choice, cx))
                .detach();
            self.default_pickers.push((bin, picker));
        }
        let custom = self.config.custom_agent.clone();
        let models = self.config.agent_defaults.get(&custom).map(|d| d.models.join(", ")).unwrap_or_default();
        self.custom_models_input.update(cx, |s, cx| s.set_value(models, window, cx));
        self.custom_agent_input.update(cx, |s, cx| s.set_value(custom, window, cx));
    }

    /// Saves the name of the custom agent and shows its command fields (G-89).
    fn save_custom_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config.custom_agent = self.custom_agent_input.read(cx).value().trim().to_string();
        self.save_config(cx);
        self.refresh_commands_of("", window, cx);
        self.notice("Saved the custom agent", cx);
    }

    fn ask_remove_custom_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let heading = format!("Remove the agent \u{201c}{}\u{201d}?", self.config.custom_agent);
        let note = "Its commands go away. You cannot undo this.";
        self.ask_delete(heading, note, "Remove", Self::remove_custom_agent, window, cx);
    }

    /// Removes the custom agent and its command fields (G-97).
    fn remove_custom_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bin = self.config.custom_agent.clone();
        self.config.remove_custom_agent();
        self.save_config(cx);
        self.refresh_commands_of(&bin, window, cx);
        self.notice("Removed the custom agent", cx);
    }

    /// Saves the "Run agent" commands of the CLI at `index` in `config.toml` (G-86).
    fn save_agent_command(&mut self, index: usize, bin: &str, cx: &mut Context<Self>) {
        let Some(CommandInputs { terminal, acp, headless, .. }) = self.command_inputs.get(index) else { return };
        let commands = AgentCommands {
            terminal: terminal.read(cx).value().trim().to_string(),
            acp: acp.read(cx).value().trim().to_string(),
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

    /// Reads the PATH and the state of the agent CLIs of "Connect" for Settings → Agents (G-40),
    /// the empty state and the menus (P-74).
    /// The reads run in the background, because the login shell can take one second or more.
    pub(in crate::app) fn refresh_agents(&mut self, cx: &mut Context<Self>) {
        let exe = connect::kartaro_exe().ok();
        let exe = exe.as_deref().and_then(|p| p.to_str()).unwrap_or("kartaro").to_string();
        cx.spawn(async move |this, cx| {
            let rows = cx
                .background_spawn(async move {
                    let path = kartaro_core::platform::login_shell_path();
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
                this.config.find_agents(kartaro_core::platform::login_shell_path());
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
        let path = kartaro_core::platform::login_shell_path().to_string();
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
                    // A connected agent shows in the menus (G-156).
                    if row.connected() {
                        this.config.unconnected_agents.retain(|b| b != target.bin);
                    }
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
