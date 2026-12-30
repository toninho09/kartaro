//! The pages Project, Columns and Archived projects of Settings (G-94).
//! Doc: docs/gui/settings/project.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, Textarea};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use kartaro_core::{Actor, CheckItem, Status};

use super::{choice, hint, page, rows, setting_block, setting_row, settings_group};
use crate::app::KartaroApp;
use crate::app::projects::Section;
use crate::theme;
use crate::theme::px;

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
            std::iter::once(("From key", ""))
                .chain(crate::app::switcher::COLOR_NAMES.into_iter().zip(kartaro_core::PROJECT_COLORS))
                .enumerate()
                .map(|(i, (label, color))| {
                    let picked = p.color == color;
                    let key = key.clone();
                    div()
                        .id(("project-color", i))
                        .size(px(22.))
                        .rounded_full()
                        .cursor_pointer()
                        .bg(theme::project_color_of(&p.key, color))
                        .border_2()
                        .border_color(if picked { ring } else { gpui::transparent_black() })
                        .when(color.is_empty(), |d| {
                            d.flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Asterisk).xsmall().text_color(gpui::white()))
                        })
                        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(label).build(window, cx))
                        .on_click(cx.listener(move |this, _, _, cx| this.save_project_color(&key, color, cx)))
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
                    "Check command",
                    Some(
                        "An agent move to Review runs this command in the folder of the agent first. A failure stops the move. Empty = no check. The number is the time limit in seconds.",
                    ),
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&self.check_command_input)))
                        .child(div().w(px(64.)).child(Input::new(&self.check_timeout_input)))
                        .child(div().text_xs().text_color(muted).child("s"))
                        .child(Button::new("save-check").label("Save").outline().small().on_click(cx.listener(
                            move |this, _, _, cx| {
                                let key = check_key.clone();
                                this.save_check(&key, cx);
                            },
                        ))),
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
                    .child(div().truncate().child(r.clone()))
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
                            let key = archive_key.clone();
                            if this.write(cx, |svc| svc.archive_project(&key, !archived)) && !archived {
                                window.close_dialog(cx);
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

    /// Saves the first check command of the project and its time limit (P-c160). It keeps the
    /// other commands until the Settings list shows all of them.
    fn save_check(&mut self, key: &str, cx: &mut Context<Self>) {
        let command = self.check_command_input.read(cx).value().trim().to_string();
        let Ok(timeout) = self.check_timeout_input.read(cx).value().trim().parse::<i64>() else {
            return self.error("the check time limit must be 1 to 3600 seconds", cx);
        };
        let mut commands = vec![CheckItem { command, timeout_s: timeout }];
        if let Ok(p) = self.svc.project(key) {
            commands.extend(p.checks.into_iter().skip(1));
        }
        if self.write(cx, |svc| svc.set_check(&Actor::Human, key, &commands)) {
            self.notice("Saved the check command", cx);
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
        self.write(cx, |svc| svc.set_wip_limit(&Actor::Human, key, value));
    }

    pub(in crate::app) fn save_project_name(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return };
        let name = self.project_name_input.read(cx).value().trim().to_string();
        self.write(cx, |svc| svc.rename_project(&key, &name));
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
