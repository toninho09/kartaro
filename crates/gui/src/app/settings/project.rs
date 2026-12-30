//! The pages Project, Columns and Archived projects of Settings (G-94).
//! Doc: docs/gui/settings/project.md

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState, Textarea};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::{Actor, CheckItem, CheckMode, CheckOnFailure, Status};

use super::{choice, hint, page, rows, setting_block, setting_row, settings_group};
use crate::app::KartaroApp;
use crate::app::projects::Section;
use crate::theme;
use crate::theme::px;

/// The time limit of a new check command row, in seconds (P-c160).
const CHECK_TIMEOUT: i64 = 300;
/// The error text of a time limit that is not a number from 1 to 3600.
const CHECK_TIMEOUT_ERROR: &str = "the check time limit must be 1 to 3600 seconds";

/// One row of the check commands in Settings: the command and its time limit.
struct CheckInput {
    command: Entity<InputState>,
    timeout: Entity<InputState>,
}

/// The text of one row of the check commands, for the tests and the change check.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CheckDraft {
    command: String,
    timeout: String,
}

/// The check commands that Settings edits (P-c160).
pub(in crate::app) struct CheckForm {
    rows: Vec<CheckInput>,
    mode: CheckMode,
    on_failure: CheckOnFailure,
}

impl Default for CheckForm {
    fn default() -> Self {
        Self { rows: Vec::new(), mode: CheckMode::Sequential, on_failure: CheckOnFailure::Stop }
    }
}

impl CheckForm {
    /// Replaces the rows, the mode and the option for a failure with the saved check list.
    /// The inputs show the saved text.
    pub(super) fn set(
        &mut self,
        checks: &[CheckItem],
        mode: CheckMode,
        on_failure: CheckOnFailure,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.rows =
            checks.iter().map(|item| new_check_input(&item.command, &item.timeout_s.to_string(), window, cx)).collect();
        self.mode = mode;
        self.on_failure = on_failure;
    }

    /// The mode of the check list in the form.
    fn mode(&self) -> CheckMode {
        self.mode
    }

    /// The option for a failure in the form.
    fn on_failure(&self) -> CheckOnFailure {
        self.on_failure
    }

    /// Adds an empty row with the default time limit.
    fn add(&mut self, window: &mut Window, cx: &mut App) {
        self.rows.push(new_check_input("", &CHECK_TIMEOUT.to_string(), window, cx));
    }

    fn remove(&mut self, index: usize) {
        if index < self.rows.len() {
            self.rows.remove(index);
        }
    }

    /// Swaps the row at `index` with the row at the new place. A place after the ends does nothing.
    fn move_row(&mut self, index: usize, by: isize) {
        let Some(to) = index.checked_add_signed(by).filter(|to| *to < self.rows.len()) else { return };
        self.rows.swap(index, to);
    }

    fn texts(&self, cx: &App) -> Vec<CheckDraft> {
        self.rows
            .iter()
            .map(|row| CheckDraft {
                command: row.command.read(cx).value().to_string(),
                timeout: row.timeout.read(cx).value().to_string(),
            })
            .collect()
    }

    /// `true` when a row is new, removed, moved or has a text that is not saved, or the mode or the
    /// option for a failure is not saved.
    pub(super) fn has_changes(
        &self,
        saved: &[CheckItem],
        saved_mode: CheckMode,
        saved_on_failure: CheckOnFailure,
        cx: &App,
    ) -> bool {
        let rows = self.texts(cx);
        self.mode != saved_mode
            || self.on_failure != saved_on_failure
            || rows.len() != saved.len()
            || rows.iter().zip(saved).any(|(row, item)| {
                row.command.trim() != item.command.trim() || row.timeout.trim() != item.timeout_s.to_string()
            })
    }

    /// The rows as the items for `Service::set_check`. A bad time limit gives the error text.
    fn items(&self, cx: &App) -> Result<Vec<CheckItem>, &'static str> {
        self.texts(cx)
            .into_iter()
            .map(|row| {
                let timeout_s = row
                    .timeout
                    .trim()
                    .parse::<i64>()
                    .ok()
                    .filter(|timeout| (1..=3600).contains(timeout))
                    .ok_or(CHECK_TIMEOUT_ERROR)?;
                Ok(CheckItem { command: row.command.trim().to_string(), timeout_s })
            })
            .collect()
    }
}

fn new_check_input(command: &str, timeout: &str, window: &mut Window, cx: &mut App) -> CheckInput {
    let command_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example make check"));
    command_input.update(cx, |input, cx| input.set_value(command, window, cx));
    let timeout_input = cx.new(|cx| InputState::new(window, cx).placeholder("300"));
    timeout_input.update(cx, |input, cx| input.set_value(timeout, window, cx));
    CheckInput { command: command_input, timeout: timeout_input }
}

impl KartaroApp {
    // decisions (G-73)
    pub(super) fn render_project_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.edited_project() else { return div().into_any_element() };
        let key = p.key.clone();
        let muted = cx.theme().muted_foreground;

        let name = setting_block(
            "Name",
            None,
            h_flex().gap_2().child(div().flex_1().child(Input::new(&self.project_name_input))).child(
                Button::new("rename-project")
                    .label("Save")
                    .primary()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.save_project_name(cx))),
            ),
            cx,
        );
        let name = v_flex()
            .child(name)
            .child(div().pb_2().text_xs().text_color(muted).child(format!("Task IDs keep the key {}.", p.key)));

        let icons = h_flex().gap_1().flex_wrap().children(
            std::iter::once(("".to_string(), None))
                .chain(
                    kartaro_core::PROJECT_ICONS.into_iter().map(|name| (name.to_string(), theme::project_icon(name))),
                )
                .enumerate()
                .map(|(i, (name, icon))| {
                    let button = choice(("project-icon", i), "", p.icon == name);
                    let button = match icon {
                        Some(icon) => button.icon(icon).tooltip(name.clone()),
                        None => button.label("Letter"),
                    };
                    let (key, name) = (key.clone(), name);
                    button.on_click(cx.listener(move |this, _, _, cx| this.save_project_icon(&key, &name, cx)))
                }),
        );
        let icon = setting_block(
            "Icon",
            Some(
                "The icon shows in the sidebar and in the project switcher. \"Letter\" shows the first letter of the key.",
            ),
            icons,
            cx,
        );

        let ring = cx.theme().foreground;
        let colors = h_flex().gap_1p5().children(
            std::iter::once(("Color from the key", ""))
                .chain(crate::app::switcher::COLOR_NAMES.into_iter().zip(kartaro_core::PROJECT_COLORS))
                .enumerate()
                .map(|(i, (label, color))| {
                    let picked = p.color == color;
                    let key = key.clone();
                    if color.is_empty() {
                        return Button::new("project-color-auto")
                            .label("Auto")
                            .small()
                            .map(|b| if picked { b.primary() } else { b.outline() })
                            .tooltip(label)
                            .on_click(cx.listener(move |this, _, _, cx| this.save_project_color(&key, color, cx)))
                            .into_any_element();
                    }
                    div()
                        .id(("project-color", i))
                        .size(px(22.))
                        .rounded_full()
                        .cursor_pointer()
                        .bg(theme::project_color_of(&p.key, color))
                        .border_2()
                        .border_color(if picked { ring } else { gpui::transparent_black() })
                        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(label).build(window, cx))
                        .on_click(cx.listener(move |this, _, _, cx| this.save_project_color(&key, color, cx)))
                        .into_any_element()
                }),
        );
        let look = rows([v_flex().child(name).into_any_element(), icon, setting_row("Color", None, colors, cx)], cx);

        let current = if self.config.gui.is_pinned(&key) {
            "Pinned".to_string()
        } else {
            self.config.gui.group_of(&key).map(str::to_string).unwrap_or_else(|| "No group".to_string())
        };
        let weak = cx.entity().downgrade();
        let mut places = vec![(Section::Pinned, "Pinned".to_string()), (Section::Ungrouped, "No group".to_string())];
        places.extend(self.config.gui.groups.iter().map(|g| (Section::Group(g.name.clone()), g.name.clone())));
        let place_key = key.clone();
        let place = Button::new("project-place")
            .label(current.clone())
            .icon(IconName::ChevronDown)
            .outline()
            .small()
            .dropdown_menu(move |mut menu, _, _| {
                for (section, label) in &places {
                    let (weak, key, section) = (weak.clone(), place_key.clone(), section.clone());
                    menu = menu.item(PopupMenuItem::new(label.clone()).checked(*label == current).on_click(
                        move |_, _, cx| {
                            let _ = weak.update(cx, |this, cx| this.place_project(&key, &section, cx));
                        },
                    ));
                }
                menu
            });
        let sidebar = rows(
            [setting_row(
                "Place in the project switcher",
                Some("Pinned projects show at the top. Manage the groups on the Sidebar page."),
                place,
                cx,
            )],
            cx,
        );

        let (paused, finish) = (p.paused, p.agents_can_finish);
        let pause_key = key.clone();
        let finish_key = key.clone();
        let wip_key = key.clone();
        let check_key = key.clone();
        let setup_key = key.clone();
        let instructions_key = key.clone();
        let agents = rows(
            [
                setting_row(
                    "Pause agents",
                    Some("next_task gives no task of this project to an agent."),
                    Switch::new("pause-agents").checked(paused).on_click(cx.listener(
                        move |this, value: &bool, _, cx| {
                            let (key, value) = (pause_key.clone(), *value);
                            this.write(cx, |svc| svc.set_paused(&Actor::Human, &key, value));
                        },
                    )),
                    cx,
                ),
                setting_row(
                    "Agents can finish",
                    Some("Agents can move tasks to Done and Archived."),
                    Switch::new("agents-finish").checked(finish).on_click(cx.listener(
                        move |this, value: &bool, _, cx| {
                            let (key, value) = (finish_key.clone(), *value);
                            this.write(cx, |svc| svc.set_agents_can_finish(&key, value));
                        },
                    )),
                    cx,
                ),
                setting_row(
                    "WIP limit for Doing",
                    Some("Maximum cards in Doing, all agents. 0 = no limit."),
                    h_flex().gap_2().child(div().w(px(64.)).child(Input::new(&self.wip_limit_input))).child(
                        Button::new("save-wip-limit").label("Save").outline().small().on_click(cx.listener(
                            move |this, _, _, cx| {
                                let key = wip_key.clone();
                                this.save_wip_limit(&key, cx);
                            },
                        )),
                    ),
                    cx,
                ),
                setting_block(
                    "Check commands",
                    Some(
                        "The commands run for an agent move to Review and before a merge. In sequential, they run in this order. The check stops at the first failure, or runs all the commands with Run all. No commands = no check. The number is the time limit of each command in seconds.",
                    ),
                    v_flex()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().text_xs().text_color(muted).child("Mode"))
                                .child(
                                    choice(("check-mode", 0u32), "Sequential", self.check_form.mode() == CheckMode::Sequential)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.check_form.mode = CheckMode::Sequential;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    choice(("check-mode", 1u32), "Parallel", self.check_form.mode() == CheckMode::Parallel)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.check_form.mode = CheckMode::Parallel;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().text_xs().text_color(muted).child("After a failure"))
                                .child(
                                    choice(("check-on-failure", 0u32), "Stop", self.check_form.on_failure() == CheckOnFailure::Stop)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.check_form.on_failure = CheckOnFailure::Stop;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    choice(("check-on-failure", 1u32), "Run all", self.check_form.on_failure() == CheckOnFailure::RunAll)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.check_form.on_failure = CheckOnFailure::RunAll;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            div().text_xs().text_color(muted).child(
                                "In parallel, all commands start together in the same folder, so they must not write the same files.",
                            ),
                        )
                        .children(self.check_form.rows.iter().enumerate().map(|(i, row)| {
                            let last = self.check_form.rows.len().saturating_sub(1);
                            let up = Button::new(("check-up", i))
                                .icon(IconName::ArrowUp)
                                .ghost()
                                .xsmall()
                                .tooltip("Move up")
                                .disabled(i == 0)
                                .on_click(cx.listener(move |this, _, _, cx| this.move_check(i, -1, cx)));
                            let down = Button::new(("check-down", i))
                                .icon(IconName::ArrowDown)
                                .ghost()
                                .xsmall()
                                .tooltip("Move down")
                                .disabled(i == last)
                                .on_click(cx.listener(move |this, _, _, cx| this.move_check(i, 1, cx)));
                            let remove = Button::new(("check-remove", i))
                                .icon(IconName::Close)
                                .ghost()
                                .xsmall()
                                .tooltip("Remove")
                                .on_click(cx.listener(move |this, _, _, cx| this.remove_check(i, cx)));
                            h_flex()
                                .gap_2()
                                .py_1()
                                .child(div().flex_1().child(Input::new(&row.command)))
                                .child(div().w(px(64.)).child(Input::new(&row.timeout)))
                                .child(div().text_xs().text_color(muted).child("s"))
                                .child(up)
                                .child(down)
                                .child(remove)
                        }))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("add-check")
                                        .icon(IconName::Plus)
                                        .label("Add command")
                                        .outline()
                                        .small()
                                        .on_click(cx.listener(|this, _, window, cx| this.add_check(window, cx))),
                                )
                                .child(Button::new("save-check").label("Save").outline().small().on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        let key = check_key.clone();
                                        this.save_check(&key, window, cx);
                                    }),
                                )),
                        ),
                    cx,
                ),
                setting_block(
                    "Setup command",
                    Some(
                        "Runs one time in each new worktree, before the agent starts. $KARTARO_REPO is the folder of the repository. A failure stops the run. Empty = no setup. The number is the time limit in seconds.",
                    ),
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&self.setup_command_input)))
                        .child(div().w(px(64.)).child(Input::new(&self.setup_timeout_input)))
                        .child(div().text_xs().text_color(muted).child("s"))
                        .child(Button::new("save-setup").label("Save").outline().small().on_click(cx.listener(
                            move |this, _, _, cx| {
                                let key = setup_key.clone();
                                this.save_setup(&key, cx);
                            },
                        ))),
                    cx,
                ),
                setting_block(
                    "Instructions",
                    Some(
                        "Goes in the prompts at {project_instructions}. The default prompts for new work, changes, reviews and plans have this field. Empty = no instructions. Maximum 8 KiB.",
                    ),
                    v_flex().gap_2().child(Textarea::new(&self.instructions_input)).child(
                        h_flex().justify_end().child(
                            Button::new("save-instructions").label("Save").outline().small().on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let key = instructions_key.clone();
                                    this.save_instructions(&key, cx);
                                },
                            )),
                        ),
                    ),
                    cx,
                ),
            ],
            cx,
        );

        let mut repos = Vec::new();
        for r in &p.repos {
            repos.push(
                h_flex()
                    .gap_2()
                    .py_2()
                    .text_sm()
                    .child(Icon::new(gpui_kit_assets::IconName::Link).xsmall())
                    .child(div().flex_1().min_w_0().truncate().child(r.clone()))
                    .child(
                        Button::new(SharedString::from(format!("unlink-{r}")))
                            .label("Unlink")
                            .ghost()
                            .xsmall()
                            .on_click({
                                let (key, remote) = (key.clone(), r.clone());
                                cx.listener(move |this, _, window, cx| this.confirm_unlink(&key, &remote, window, cx))
                            }),
                    )
                    .into_any_element(),
            );
        }
        if repos.is_empty() {
            repos.push(hint("No repository. Agents in a linked folder use this project.", cx));
        }
        repos.push(
            div()
                .py_2()
                .child(
                    Button::new("link-repo")
                        .icon(IconName::Folder)
                        .label("Link repository folder…")
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.pick_repo_folder(window, cx))),
                )
                .into_any_element(),
        );

        let archived = p.archived;
        let archive_key = key.clone();
        let delete_key = key;
        let danger = rows(
            [
                setting_row(
                    if archived { "Unarchive project" } else { "Archive project" },
                    Some("An archived project leaves the project switcher. Its tasks stay."),
                    Button::new("archive-project")
                        .icon(gpui_kit_assets::IconName::Archive)
                        .label(if archived { "Unarchive" } else { "Archive" })
                        .outline()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if archived {
                                this.write(cx, |svc| svc.archive_project(&archive_key, false));
                            } else {
                                this.confirm_archive(&archive_key, window, cx);
                            }
                        })),
                    cx,
                ),
                setting_row(
                    "Delete project",
                    Some("Deletes the project and all its tasks. You type the key to confirm."),
                    Button::new("delete-project")
                        .icon(IconName::Delete)
                        .label("Delete project…")
                        .danger()
                        .small()
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.open_delete_project(&delete_key, window, cx)),
                        ),
                    cx,
                ),
            ],
            cx,
        );

        page([
            settings_group(IconName::Palette.into(), "Look", look, cx),
            settings_group(IconName::PanelLeft.into(), "Sidebar", sidebar, cx),
            settings_group(IconName::Bot.into(), "Agents", agents, cx),
            settings_group(gpui_kit_assets::IconName::Link.into(), "Repositories", rows(repos, cx), cx),
            settings_group(IconName::TriangleAlert.into(), "Archive and delete", danger, cx),
        ])
    }

    pub(super) fn render_columns_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.edited_project() else { return div().into_any_element() };
        let key = p.key.clone();
        let list = self.config.gui.columns_for(&key);
        let mut items = Vec::new();
        for status in Status::ALL {
            let position = list.iter().position(|s| *s == status);
            let mut row = h_flex().gap_2().py_1p5().items_center().child(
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
                                crate::app::prefs::add_column(&mut next, status);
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
                let move_button = |id: &'static str, icon: IconName, delta: isize, disabled: bool| {
                    let key = key.clone();
                    Button::new((id, status.index())).icon(icon).ghost().xsmall().disabled(disabled).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let mut next = this.config.gui.columns_for(&key);
                            if let Some(pos) = next.iter().position(|s| *s == status)
                                && let Some(to) = pos.checked_add_signed(delta).filter(|to| *to < next.len())
                            {
                                next.swap(pos, to);
                                this.save_columns(&key, next, cx);
                            }
                        }),
                    )
                };
                row = row.child(move_button("column-up", IconName::ArrowUp, -1, pos == 0)).child(move_button(
                    "column-down",
                    IconName::ArrowDown,
                    1,
                    pos + 1 == list.len(),
                ));
            }
            items.push(row.into_any_element());
        }
        let content = v_flex()
            .child(hint(
                "The visible columns in their order. A hidden column shows as a thin strip on the board; a click on the strip shows it again.",
                cx,
            ))
            .child(rows(items, cx));
        page([settings_group(Icon::new(gpui_kit_assets::IconName::Kanban), "Columns", content, cx)])
    }

    pub(super) fn render_archived_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let items = self.archived_projects.iter().map(|p| {
            let key = p.key.clone();
            h_flex()
                .gap_2()
                .py_1p5()
                .child(div().flex_1().text_sm().truncate().child(format!("{} ({})", p.name, p.key)))
                .child(Button::new(("unarchive", p.id as u64)).label("Unarchive").outline().small().on_click(
                    cx.listener(move |this, _, _, cx| {
                        let key = key.clone();
                        this.write(cx, |svc| svc.archive_project(&key, false));
                    }),
                ))
                .into_any_element()
        });
        let items: Vec<_> = items.collect();
        page([settings_group(Icon::new(gpui_kit_assets::IconName::Archive), "Archived projects", rows(items, cx), cx)])
    }

    /// Loads the check commands of the open project into the fields of Settings.
    pub(in crate::app) fn refresh_check_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (checks, mode, on_failure) =
            self.edited_project().map(|p| (p.checks.clone(), p.check_mode, p.check_on_failure)).unwrap_or_default();
        self.check_form.set(&checks, mode, on_failure, window, cx);
    }

    fn add_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_form.add(window, cx);
        cx.notify();
    }

    fn remove_check(&mut self, index: usize, cx: &mut Context<Self>) {
        self.check_form.remove(index);
        cx.notify();
    }

    fn move_check(&mut self, index: usize, by: isize, cx: &mut Context<Self>) {
        self.check_form.move_row(index, by);
        cx.notify();
    }

    /// Saves the list of check commands of the project (P-c160). An empty command is ignored.
    /// A bad time limit saves nothing and shows the error text.
    fn save_check(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let commands = match self.check_form.items(cx) {
            Ok(commands) => commands,
            Err(text) => return self.error(text, cx),
        };
        let mode = self.check_form.mode();
        let on_failure = self.check_form.on_failure();
        if self.write(cx, |svc| svc.set_check(&Actor::Human, key, &commands, mode, on_failure)) {
            let p = self.svc.project(key).ok();
            let saved = p.as_ref().map(|p| p.checks.clone()).unwrap_or_default();
            let saved_mode = p.as_ref().map(|p| p.check_mode).unwrap_or_default();
            let saved_on_failure = p.map(|p| p.check_on_failure).unwrap_or_default();
            self.check_form.set(&saved, saved_mode, saved_on_failure, window, cx);
            self.notice("Saved the check commands", cx);
        }
    }

    /// Saves the setup command of the worktrees and its time limit (P-64).
    fn save_setup(&mut self, key: &str, cx: &mut Context<Self>) {
        let command = self.setup_command_input.read(cx).value().trim().to_string();
        let Ok(timeout) = self.setup_timeout_input.read(cx).value().trim().parse::<i64>() else {
            return self.error("the setup time limit must be 1 to 3600 seconds", cx);
        };
        if self.write(cx, |svc| svc.set_setup(&Actor::Human, key, &command, timeout)) {
            self.notice("Saved the setup command", cx);
        }
    }

    /// Saves the instructions of the project (P-69).
    fn save_instructions(&mut self, key: &str, cx: &mut Context<Self>) {
        let text = self.instructions_input.read(cx).value().to_string();
        if self.write(cx, |svc| svc.set_project_instructions(&Actor::Human, key, &text)) {
            self.notice("Saved the project instructions", cx);
        }
    }

    fn save_wip_limit(&mut self, key: &str, cx: &mut Context<Self>) {
        let text = self.wip_limit_input.read(cx).value().trim().to_string();
        let value: i64 = match text.parse() {
            Ok(v) if v >= 0 => v,
            _ => return self.error("WIP limit must be a number of 0 or more", cx),
        };
        if self.write(cx, |svc| svc.set_wip_limit(&Actor::Human, key, value)) {
            self.notice("Saved", cx);
        }
    }

    pub(in crate::app) fn save_project_name(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return };
        let name = self.project_name_input.read(cx).value().trim().to_string();
        if self.write(cx, |svc| svc.rename_project(&key, &name)) {
            self.notice("Saved", cx);
        }
    }

    /// Saves the icon of the project. An empty name gives the first letter (G-59).
    pub(in crate::app) fn save_project_icon(&mut self, key: &str, icon: &str, cx: &mut Context<Self>) {
        self.write(cx, |svc| svc.set_project_icon(key, icon));
    }

    /// Saves the color of the project. An empty value gives the color from the key (G-62).
    pub(in crate::app) fn save_project_color(&mut self, key: &str, color: &str, cx: &mut Context<Self>) {
        self.write(cx, |svc| svc.set_project_color(key, color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use kartaro_core::Service;

    fn check(command: &str, timeout_s: i64) -> CheckItem {
        CheckItem { command: command.into(), timeout_s }
    }

    fn texts(form: &CheckForm, cx: &App) -> Vec<(String, String)> {
        form.texts(cx).into_iter().map(|row| (row.command, row.timeout)).collect()
    }

    #[gpui::test]
    fn the_check_rows_add_move_remove_and_save(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let cx = cx.add_empty_window();
        let mut form = CheckForm::default();
        cx.update(|window, cx| {
            form.set(&[check("make fmt", 120)], CheckMode::Sequential, CheckOnFailure::Stop, window, cx);
            assert_eq!(form.rows.len(), 1);
            assert_eq!(texts(&form, cx), [("make fmt".into(), "120".into())]);

            form.add(window, cx);
            form.add(window, cx);
            assert_eq!(texts(&form, cx)[1], (String::new(), "300".into()));
            form.rows[1].command.update(cx, |input, cx| input.set_value("make test", window, cx));
            form.rows[1].timeout.update(cx, |input, cx| input.set_value("600", window, cx));
            form.rows[2].command.update(cx, |input, cx| input.set_value("make deny", window, cx));

            form.move_row(2, -1);
            assert_eq!(
                texts(&form, cx),
                [
                    ("make fmt".into(), "120".into()),
                    ("make deny".into(), "300".into()),
                    ("make test".into(), "600".into()),
                ]
            );
            form.move_row(0, -1);
            assert_eq!(texts(&form, cx)[0].0, "make fmt");
            form.move_row(2, 1);
            assert_eq!(texts(&form, cx)[2].0, "make test");
            form.remove(1);
            assert_eq!(texts(&form, cx), [("make fmt".into(), "120".into()), ("make test".into(), "600".into())]);
            assert_eq!(form.items(cx), Ok(vec![check("make fmt", 120), check("make test", 600)]));
        });

        // Save replaces the rows with the saved list.
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        let items = cx.update(|_, cx| form.items(cx)).unwrap();
        svc.set_check(&Actor::Human, "api", &items, CheckMode::Sequential, CheckOnFailure::Stop).unwrap();
        let saved = svc.project("api").unwrap().checks;
        let saved_mode = svc.project("api").unwrap().check_mode;
        cx.update(|window, cx| {
            form.set(&saved, saved_mode, CheckOnFailure::Stop, window, cx);
            assert_eq!(form.items(cx), Ok(items));
            assert!(!form.has_changes(&saved, saved_mode, CheckOnFailure::Stop, cx));
        });
    }

    #[gpui::test]
    fn an_empty_list_saves_and_removes_the_check(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let cx = cx.add_empty_window();
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        svc.set_check(&Actor::Human, "api", &[check("make check", 300)], CheckMode::Sequential, CheckOnFailure::Stop)
            .unwrap();
        let mut form = CheckForm::default();
        let saved_mode = svc.project("api").unwrap().check_mode;
        let saved = svc.project("api").unwrap().checks;
        cx.update(|window, cx| {
            form.set(&saved, saved_mode, CheckOnFailure::Stop, window, cx);
            form.remove(0);
            assert_eq!(form.items(cx), Ok(vec![]));
        });
        let items = cx.update(|_, cx| form.items(cx)).unwrap();
        svc.set_check(&Actor::Human, "api", &items, CheckMode::Sequential, CheckOnFailure::Stop).unwrap();
        let saved = svc.project("api").unwrap().checks;
        cx.update(|window, cx| {
            form.set(&saved, saved_mode, CheckOnFailure::Stop, window, cx);
            assert!(form.rows.is_empty());
            assert!(!form.has_changes(&saved, saved_mode, CheckOnFailure::Stop, cx));
        });
    }

    #[gpui::test]
    fn a_bad_limit_saves_nothing(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let cx = cx.add_empty_window();
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        let before = [check("make check", 300)];
        svc.set_check(&Actor::Human, "api", &before, CheckMode::Sequential, CheckOnFailure::Stop).unwrap();
        let mut form = CheckForm::default();
        let before = svc.project("api").unwrap().checks;
        cx.update(|window, cx| {
            form.set(&before, CheckMode::Sequential, CheckOnFailure::Stop, window, cx);
            for bad in ["0", "3601", "x", ""] {
                form.rows[0].timeout.update(cx, |input, cx| input.set_value(bad, window, cx));
                assert_eq!(form.items(cx), Err(CHECK_TIMEOUT_ERROR));
            }
        });
        // The save calls Service only with a valid list.
        assert_eq!(svc.project("api").unwrap().checks, before);
    }

    #[gpui::test]
    fn the_changes_detection_sees_a_new_removed_or_moved_row(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let cx = cx.add_empty_window();
        let saved = [check("make fmt", 300), check("make test", 600)];
        let mut form = CheckForm::default();
        cx.update(|window, cx| {
            form.set(&saved, CheckMode::Sequential, CheckOnFailure::Stop, window, cx);
            assert!(!form.has_changes(&saved, CheckMode::Sequential, CheckOnFailure::Stop, cx));

            form.rows[0].command.update(cx, |input, cx| input.set_value("make fmt-check", window, cx));
            assert!(form.has_changes(&saved, CheckMode::Sequential, CheckOnFailure::Stop, cx));
            form.set(&saved, CheckMode::Sequential, CheckOnFailure::Stop, window, cx);

            form.move_row(1, -1);
            assert!(form.has_changes(&saved, CheckMode::Sequential, CheckOnFailure::Stop, cx));
            form.set(&saved, CheckMode::Sequential, CheckOnFailure::Stop, window, cx);

            form.add(window, cx);
            assert!(form.has_changes(&saved, CheckMode::Sequential, CheckOnFailure::Stop, cx));
            form.set(&saved, CheckMode::Sequential, CheckOnFailure::Stop, window, cx);

            form.remove(0);
            assert!(form.has_changes(&saved, CheckMode::Sequential, CheckOnFailure::Stop, cx));
            form.set(&saved, CheckMode::Sequential, CheckOnFailure::Stop, window, cx);
            assert!(!form.has_changes(&saved, CheckMode::Sequential, CheckOnFailure::Stop, cx));

            form.mode = CheckMode::Parallel;
            assert!(form.has_changes(&saved, CheckMode::Sequential, CheckOnFailure::Stop, cx));
            assert!(!form.has_changes(&saved, CheckMode::Parallel, CheckOnFailure::Stop, cx));
        });
    }

    #[gpui::test]
    fn the_check_mode_is_saved(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let cx = cx.add_empty_window();
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        let mut form = CheckForm::default();
        cx.update(|window, cx| {
            form.set(&[], CheckMode::Sequential, CheckOnFailure::Stop, window, cx);
            form.mode = CheckMode::Parallel;
            assert_eq!(form.mode(), CheckMode::Parallel);
        });
        let mode = cx.update(|_, _| form.mode());
        svc.set_check(&Actor::Human, "api", &[], mode, CheckOnFailure::Stop).unwrap();
        let p = svc.project("api").unwrap();
        assert_eq!(p.check_mode, CheckMode::Parallel);
        cx.update(|window, cx| {
            form.set(&p.checks, p.check_mode, p.check_on_failure, window, cx);
            assert_eq!(form.mode(), CheckMode::Parallel);
            assert!(!form.has_changes(&p.checks, p.check_mode, p.check_on_failure, cx));
        });
    }

    #[gpui::test]
    fn a_change_of_project_shows_the_list_of_the_new_project(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let cx = cx.add_empty_window();
        let mut form = CheckForm::default();
        let web = [check("npm test", 300), check("npm run lint", 60)];
        cx.update(|window, cx| {
            form.set(&[check("make check", 120)], CheckMode::Sequential, CheckOnFailure::Stop, window, cx);
            assert_eq!(texts(&form, cx), [("make check".into(), "120".into())]);
            form.set(&web, CheckMode::Parallel, CheckOnFailure::Stop, window, cx);
            assert_eq!(texts(&form, cx), [("npm test".into(), "300".into()), ("npm run lint".into(), "60".into())]);
            assert_eq!(form.mode(), CheckMode::Parallel);
            assert!(!form.has_changes(&web, CheckMode::Parallel, CheckOnFailure::Stop, cx));
        });
    }
    #[gpui::test]
    fn the_on_failure_option_is_saved_and_checked_for_changes(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let cx = cx.add_empty_window();
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        let app = cx.update(|window, cx| {
            let app = cx.new(|cx| {
                KartaroApp::new(
                    svc,
                    Ok(kartaro_core::config::Config::default()),
                    crate::RunOptions::default(),
                    None,
                    window,
                    cx,
                )
            });
            app.update(cx, |app, cx| {
                app.project_edit_key = Some("api".to_string());
                app.check_form.set(&[], CheckMode::Sequential, CheckOnFailure::Stop, window, cx);
            });
            app
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                assert_eq!(app.check_form.on_failure(), CheckOnFailure::Stop);
                assert!(!app.check_form.has_changes(&[], CheckMode::Sequential, CheckOnFailure::Stop, cx));
                app.check_form.on_failure = CheckOnFailure::RunAll;
                assert_eq!(app.check_form.on_failure(), CheckOnFailure::RunAll);
                assert!(app.check_form.has_changes(&[], CheckMode::Sequential, CheckOnFailure::Stop, cx));
                assert!(!app.check_form.has_changes(&[], CheckMode::Sequential, CheckOnFailure::RunAll, cx));
                // The Settings button calls this save path.
                app.save_check("api", window, cx);
                assert_eq!(app.svc.project("api").unwrap().check_on_failure, CheckOnFailure::RunAll);
                assert_eq!(app.check_form.on_failure(), CheckOnFailure::RunAll);
                assert!(!app.check_form.has_changes(&[], CheckMode::Sequential, CheckOnFailure::RunAll, cx));
            });
        });
    }
}
